use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::Context;
use bytes::Bytes;
use http::header::HOST;
use http::uri::Authority;
use http::{HeaderName, HeaderValue};
use http_body_util::{BodyExt, Empty, Full, combinators::BoxBody};
use hyper::service::service_fn;
use hyper::upgrade::Upgraded;
use hyper::{Method, Request, Response};
use hyper::{body, client, server};
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{OwnedSemaphorePermit, Semaphore},
    time,
};
use tracing::{debug, error, warn};

use super::{Config, TUNNEL_STATUS_SUCCESS};
use crate::auth::Authenticator;

type ConnectionPermit = Arc<Mutex<Option<OwnedSemaphorePermit>>>;

pub async fn start(
    addr: SocketAddr,
    tunnel_addr: Option<String>,
    config: Config,
    authenticator: Option<Arc<Authenticator>>,
) -> anyhow::Result<()> {
    let l = TcpListener::bind(addr)
        .await
        .with_context(|| format!("bind HTTP proxy on {addr}"))?;
    tracing::info!("HTTP proxy listening on {addr}");

    let semaphore = Arc::new(Semaphore::new(config.max_connections));

    loop {
        match l.accept().await {
            Err(e) => {
                error!("An error occurred while calling listener.accept: {}", e);
                time::sleep(Duration::from_secs(1)).await;
            }
            Ok((s, peer_addr)) => {
                let permit = match semaphore.clone().try_acquire_owned() {
                    Ok(permit) => permit,
                    Err(_) => {
                        warn!(
                            "HTTP connection limit ({}) reached, rejecting {}",
                            config.max_connections, peer_addr
                        );
                        drop(s);
                        continue;
                    }
                };
                let tunnel_addr = tunnel_addr.clone();
                let authenticator = authenticator.clone();
                let permit: ConnectionPermit = Arc::new(Mutex::new(Some(permit)));
                tokio::spawn(async move {
                    handle_socket(s, tunnel_addr, config, permit, authenticator).await;
                });
            }
        }
    }
}

async fn handle_socket(
    s: TcpStream,
    tunnel_addr: Option<String>,
    config: Config,
    permit: ConnectionPermit,
    authenticator: Option<Arc<Authenticator>>,
) {
    if let Err(err) = server::conn::http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(Some(config.handshake_timeout))
        .preserve_header_case(true)
        .title_case_headers(true)
        .serve_connection(
            TokioIo::new(s),
            service_fn(move |req: Request<body::Incoming>| {
                let tunnel_addr = tunnel_addr.clone();
                let permit = permit.clone();
                let authenticator = authenticator.clone();
                async move { proxy(req, tunnel_addr, config, permit, authenticator).await }
            }),
        )
        .with_upgrades()
        .await
    {
        error!("Failed to serve connection: {:?}", err);
    }
}

async fn proxy(
    mut req: Request<body::Incoming>,
    tunnel_addr: Option<String>,
    config: Config,
    permit: ConnectionPermit,
    authenticator: Option<Arc<Authenticator>>,
) -> Result<Response<BoxBody<Bytes, hyper::Error>>, hyper::Error> {
    debug!("req: {:?}", req);

    if let Some(authenticator) = authenticator.as_deref()
        && !authenticator.verify_basic(req.headers())
    {
        debug!("proxy authentication failed");
        return Ok(proxy_authentication_required());
    }

    if req.method() == Method::CONNECT {
        let authority = match connect_authority(&req) {
            Ok(authority) => authority,
            Err(message) => {
                error!("invalid CONNECT request: {}: {}", req.uri(), message);
                return Ok(bad_request(message));
            }
        };

        // Connect to the tunnel destination before sending a successful
        // response. RFC 9110 Section 9.3.6: "Any 2xx (Successful) response
        // indicates that the sender (and all inbound proxies) will switch to
        // tunnel mode immediately after the response header section; ...
        // Any response other than a successful response indicates that the
        // tunnel has not yet been formed."
        let upstream = match tokio::time::timeout(
            config.connect_timeout,
            connect_tunnel_target(authority.as_str(), tunnel_addr.as_deref()),
        )
        .await
        {
            Ok(Ok(stream)) => stream,
            Ok(Err(err)) => {
                error!("Failed to connect tunnel to {}: {}", authority, err);
                return Ok(bad_gateway("bad gateway"));
            }
            Err(_) => {
                error!(
                    "Timed out connecting tunnel to {} after {:?}",
                    authority, config.connect_timeout
                );
                return Ok(bad_gateway("bad gateway"));
            }
        };

        tokio::task::spawn(async move {
            // serve_connection completes as soon as the connection is
            // upgraded, so keep the connection-limit permit in the tunnel
            // task for the lifetime of the tunnel.
            let _permit = permit.lock().ok().and_then(|mut slot| slot.take());
            match hyper::upgrade::on(req).await {
                Ok(upgraded) => {
                    if let Err(e) = tunnel(upgraded, upstream, config.idle_timeout).await {
                        error!("tunnel error: {}", e);
                    };
                }
                Err(e) => error!("upgrade error: {}", e),
            }
        });
        Ok(Response::new(empty()))
    } else {
        let authority = match target_authority(&req) {
            Ok(authority) => authority,
            Err(message) => {
                debug!("bad request: {}", message);
                return Ok(bad_request(message));
            }
        };

        if let Some(scheme) = req.uri().scheme_str() {
            if scheme.eq_ignore_ascii_case("https") {
                error!("HTTPS absolute-form is not supported; use CONNECT");
                return Ok(not_implemented(
                    "HTTPS absolute-form is not supported; use CONNECT",
                ));
            }
            if !scheme.eq_ignore_ascii_case("http") {
                return Ok(bad_request("unsupported URI scheme"));
            }
        }

        match apply_max_forwards(&mut req) {
            Ok(MaxForwardsAction::Forward) => {}
            Ok(MaxForwardsAction::RespondAsFinal) => {
                return Ok(final_recipient_response(&req));
            }
            Err(message) => {
                error!("invalid Max-Forwards header: {}", message);
                return Ok(bad_request("invalid Max-Forwards header"));
            }
        }

        let port = authority.port_u16().unwrap_or(80);
        let addr = format!("{}:{}", authority.host(), port);

        // RFC 9110 Section 7.6.1: remove Connection and every header field
        // named by it, plus the other hop-by-hop and proxy-only fields, before
        // forwarding the request. Do this before setting Host so that a
        // "Connection: Host" option cannot remove the validated Host.
        let hop_by_hop_names = strip_hop_by_hop_headers(req.headers_mut());

        // RFC 9112 Section 3.2.2: a proxy that forwards a request received in
        // absolute-form MUST generate a new Host field value based on the
        // request-target rather than forward the received Host field value.
        let host_header = match HeaderValue::from_str(authority.as_str()) {
            Ok(value) => value,
            Err(_) => return Ok(bad_request("invalid authority")),
        };
        req.headers_mut().remove(HOST);
        req.headers_mut().insert(HOST, host_header);

        // RFC 9110 Section 7.6.3: an intermediary SHOULD add a Via field.
        req.headers_mut()
            .append(http::header::VIA, HeaderValue::from_static("1.1 bubble"));

        // Forward an origin-form request-target to the origin server.
        // RFC 9112 Section 3.2.4: for an absolute-form OPTIONS request whose
        // URI has an empty path and no query component, the last proxy MUST
        // send "*" as the request-target.
        let target = if req.method() == Method::OPTIONS
            && req.uri().scheme_str().is_some()
            && req.uri().query().is_none()
            && req.uri().path() == "/"
        {
            "*"
        } else {
            req.uri()
                .path_and_query()
                .map(|pq| pq.as_str())
                .filter(|pq| !pq.is_empty())
                .unwrap_or("/")
        };
        let origin_form: http::Uri = match target.parse() {
            Ok(uri) => uri,
            Err(_) => return Ok(bad_request("invalid request target")),
        };
        *req.uri_mut() = origin_form;

        // RFC 9110 Section 7.6.1 also requires removing trailer fields whose
        // names match a Connection option.
        let (parts, body) = req.into_parts();
        let body = body.map_frame(move |mut frame| {
            if let Some(trailers) = frame.trailers_mut() {
                for name in &hop_by_hop_names {
                    trailers.remove(name);
                }
            }
            frame
        });
        let req = Request::from_parts(parts, body);

        let stream =
            match tokio::time::timeout(config.connect_timeout, TcpStream::connect(addr.as_str()))
                .await
            {
                Ok(Ok(stream)) => stream,
                Ok(Err(err)) => {
                    error!("Failed to connect to {}: {}", addr, err);
                    return Ok(bad_gateway("bad gateway"));
                }
                Err(_) => {
                    error!(
                        "Timed out connecting to {} after {:?}",
                        addr, config.connect_timeout
                    );
                    return Ok(bad_gateway("bad gateway"));
                }
            };

        let handshake = client::conn::http1::Builder::new()
            .preserve_header_case(true)
            .title_case_headers(true)
            .handshake(TokioIo::new(stream));
        let (mut sender, conn) = match tokio::time::timeout(config.connect_timeout, handshake).await
        {
            Ok(Ok(parts)) => parts,
            Ok(Err(err)) => {
                error!("Failed to handshake with {}: {:?}", addr, err);
                return Ok(bad_gateway("bad gateway"));
            }
            Err(_) => {
                error!(
                    "Timed out handshaking with {} after {:?}",
                    addr, config.connect_timeout
                );
                return Ok(bad_gateway("bad gateway"));
            }
        };
        let conn_task = tokio::task::spawn(async move {
            if let Err(err) = conn.await {
                error!("Connection failed: {:?}", err);
            }
        });

        let resp =
            match tokio::time::timeout(config.response_timeout, sender.send_request(req)).await {
                Ok(Ok(resp)) => resp,
                Ok(Err(err)) => {
                    error!("Failed to send request to {}: {:?}", addr, err);
                    conn_task.abort();
                    return Ok(bad_gateway("bad gateway"));
                }
                Err(_) => {
                    error!(
                        "Timed out waiting for response from {} after {:?}",
                        addr, config.response_timeout
                    );
                    conn_task.abort();
                    return Ok(gateway_timeout("gateway timeout"));
                }
            };
        // RFC 9110 Section 7.6.1 applies in the response direction too:
        // strip Connection and all hop-by-hop/proxy-only fields, and filter
        // trailer fields named by Connection.
        let (mut parts, body) = resp.into_parts();
        let hop_by_hop_names = strip_hop_by_hop_headers(&mut parts.headers);
        // RFC 9110 Section 7.6.3: an intermediary SHOULD add Via to responses
        // as well as requests.
        parts
            .headers
            .append(http::header::VIA, HeaderValue::from_static("1.1 bubble"));
        let body = body.map_frame(move |mut frame| {
            if let Some(trailers) = frame.trailers_mut() {
                for name in &hop_by_hop_names {
                    trailers.remove(name);
                }
            }
            frame
        });
        Ok(Response::from_parts(parts, body.boxed()))
    }
}

#[derive(Debug, PartialEq, Eq)]
enum MaxForwardsAction {
    Forward,
    RespondAsFinal,
}

/// Apply RFC 9110 Section 7.6.2 for TRACE and OPTIONS requests.
fn apply_max_forwards<B>(req: &mut Request<B>) -> Result<MaxForwardsAction, &'static str> {
    if !matches!(*req.method(), Method::OPTIONS | Method::TRACE) {
        return Ok(MaxForwardsAction::Forward);
    }

    let mut values = req.headers().get_all(http::header::MAX_FORWARDS).iter();
    let Some(value) = values.next() else {
        return Ok(MaxForwardsAction::Forward);
    };
    if values.next().is_some() {
        return Err("multiple Max-Forwards header fields");
    }

    let value = value
        .to_str()
        .map_err(|_| "invalid Max-Forwards header value")?;
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err("invalid Max-Forwards header value");
    }
    let value: u64 = value
        .parse()
        .map_err(|_| "invalid Max-Forwards header value")?;

    if value == 0 {
        return Ok(MaxForwardsAction::RespondAsFinal);
    }

    let next = HeaderValue::from_str(&(value - 1).to_string())
        .map_err(|_| "invalid Max-Forwards header value")?;
    req.headers_mut().insert(http::header::MAX_FORWARDS, next);
    Ok(MaxForwardsAction::Forward)
}

fn final_recipient_response<B>(req: &Request<B>) -> Response<BoxBody<Bytes, hyper::Error>> {
    match *req.method() {
        Method::OPTIONS => {
            let mut resp = status_response(http::StatusCode::OK, "");
            resp.headers_mut().insert(
                http::header::ALLOW,
                HeaderValue::from_static(
                    "CONNECT, DELETE, GET, HEAD, OPTIONS, PATCH, POST, PUT, TRACE",
                ),
            );
            resp
        }
        Method::TRACE => trace_response(req),
        _ => status_response(http::StatusCode::OK, ""),
    }
}

fn trace_response<B>(req: &Request<B>) -> Response<BoxBody<Bytes, hyper::Error>> {
    let mut message = format!("{} {} {:?}\r\n", req.method(), req.uri(), req.version());
    for (name, value) in req.headers() {
        if matches!(
            name.as_str(),
            "authorization" | "proxy-authorization" | "cookie"
        ) {
            continue;
        }
        message.push_str(&format!(
            "{}: {}\r\n",
            name,
            String::from_utf8_lossy(value.as_bytes())
        ));
    }
    message.push_str("\r\n");

    let mut resp = Response::new(full(message.into_bytes()));
    resp.headers_mut().insert(
        http::header::CONTENT_TYPE,
        HeaderValue::from_static("message/http"),
    );
    resp
}

const HOP_BY_HOP_HEADERS: [&str; 9] = [
    "proxy-authenticate",
    "proxy-authentication-info",
    "proxy-authorization",
    "proxy-connection",
    "keep-alive",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

/// Remove hop-by-hop and proxy-only header fields from a request that is
/// about to be forwarded to an origin server.
///
/// RFC 9110 Section 7.6.1 ("Connection"):
///
/// - An intermediary MUST parse `Connection` and, for every connection-option,
///   remove the header or trailer field(s) with the same name, then remove
///   `Connection` itself.
/// - Intermediaries SHOULD also remove `Proxy-Connection`, `Keep-Alive`, `TE`,
///   `Transfer-Encoding` and `Upgrade`.
///
/// `Proxy-Authorization`, `Proxy-Authenticate` and
/// `Proxy-Authentication-Info` apply only to the next inbound proxy
/// (RFC 9110 Section 11.7) and MUST NOT leak to an origin server.
///
/// Returns the field names that must also be stripped from trailer fields.
fn strip_hop_by_hop_headers(headers: &mut http::HeaderMap) -> Vec<HeaderName> {
    let mut names: Vec<HeaderName> = Vec::new();

    for value in headers.get_all(http::header::CONNECTION) {
        let Ok(value) = value.to_str() else {
            continue;
        };
        for option in value.split(',') {
            let option = option.trim();
            if option.is_empty() {
                continue;
            }
            if let Ok(name) = HeaderName::from_bytes(option.as_bytes())
                && !names.contains(&name)
            {
                names.push(name);
            }
        }
    }

    for name in HOP_BY_HOP_HEADERS {
        let name = HeaderName::from_static(name);
        if !names.contains(&name) {
            names.push(name);
        }
    }

    headers.remove(http::header::CONNECTION);
    for name in &names {
        headers.remove(name);
    }

    names
}

fn request_host_header<B>(req: &Request<B>) -> Result<Option<Authority>, &'static str> {
    let mut host_values = req.headers().get_all(HOST).iter();
    let host_header = match (host_values.next(), host_values.next()) {
        (Some(_), Some(_)) => return Err("multiple Host header fields"),
        (Some(value), None) => Some(value),
        (None, _) => None,
    };

    // RFC 9112 Section 3.2: a server MUST respond with 400 to any HTTP/1.1
    // request message that lacks a Host header field. HTTP/1.0 clients may
    // omit Host when the request-target is in absolute-form.
    if req.version() == http::Version::HTTP_11 && host_header.is_none() {
        return Err("missing Host header field");
    }

    // Validate the Host header whenever present, even if it is not used for
    // routing (absolute-form or CONNECT).
    match host_header {
        Some(value) => Ok(Some(parse_host_header(value)?)),
        None => Ok(None),
    }
}

fn connect_authority<B>(req: &Request<B>) -> Result<Authority, &'static str> {
    // Every HTTP/1.1 request must carry exactly one valid Host header
    // (RFC 9112 Section 3.2), even though CONNECT routing uses the
    // request-target.
    request_host_header(req)?;

    // RFC 9112 Section 3.2.3 and RFC 9110 Section 9.3.6: CONNECT uses the
    // authority-form request-target only: uri-host ":" port, with no scheme
    // or path component.
    if req.uri().scheme_str().is_some() || req.uri().path_and_query().is_some() {
        return Err("CONNECT request-target must be in authority-form");
    }

    let authority = req.uri().authority().ok_or("missing authority")?;
    let authority = validate_authority(authority.clone())?;

    // RFC 9110 Section 9.3.6: "There is no default port; a client MUST send
    // the port number even if the CONNECT request is based on a URI
    // reference that contains an authority component with an elided port
    // (Section 4.1). ... A server MUST reject a CONNECT request that targets
    // an empty or invalid port number, typically by responding with a 400
    // (Bad Request) status code."
    match authority.port_u16() {
        Some(port) if port != 0 => Ok(authority),
        _ => Err("invalid port in CONNECT request-target"),
    }
}

fn target_authority<B>(req: &Request<B>) -> Result<Authority, &'static str> {
    let host_authority = request_host_header(req)?;

    match req.uri().scheme_str() {
        // absolute-form: use the authority of the request-target and ignore
        // the received Host header for routing.
        Some(_) => {
            let authority = req
                .uri()
                .authority()
                .ok_or("absolute-form request-target has no authority")?;
            validate_authority(authority.clone())
        }
        // origin-form (or asterisk-form): reconstruct the authority from Host.
        None => host_authority.ok_or("missing Host header field"),
    }
}

fn parse_host_header(value: &HeaderValue) -> Result<Authority, &'static str> {
    let value = value.to_str().map_err(|_| "invalid Host header field")?;
    let authority = value
        .parse::<Authority>()
        .map_err(|_| "invalid Host header field")?;
    validate_authority(authority)
}

fn validate_authority(authority: Authority) -> Result<Authority, &'static str> {
    // Host = uri-host [ ":" port ] (RFC 9110 Section 7.2); userinfo is not
    // part of a Host header field.
    let raw = authority.as_str();
    if raw.contains('@') {
        return Err("invalid authority: userinfo is not allowed");
    }

    let host = authority.host();
    if host.is_empty() || host == "[]" {
        return Err("invalid authority: missing host");
    }

    // Authority::port() silently returns None for an invalid port, so
    // validate the port text explicitly.
    let rest = &raw[host.len()..];
    if !rest.is_empty() {
        let port = rest.strip_prefix(':').ok_or("invalid authority")?;
        if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
            return Err("invalid authority: invalid port");
        }
        if port.parse::<u16>().is_err() {
            return Err("invalid authority: invalid port");
        }
    }

    Ok(authority)
}

fn bad_request(message: &'static str) -> Response<BoxBody<Bytes, hyper::Error>> {
    status_response(http::StatusCode::BAD_REQUEST, message)
}

fn bad_gateway(message: &'static str) -> Response<BoxBody<Bytes, hyper::Error>> {
    status_response(http::StatusCode::BAD_GATEWAY, message)
}

fn not_implemented(message: &'static str) -> Response<BoxBody<Bytes, hyper::Error>> {
    status_response(http::StatusCode::NOT_IMPLEMENTED, message)
}

fn gateway_timeout(message: &'static str) -> Response<BoxBody<Bytes, hyper::Error>> {
    status_response(http::StatusCode::GATEWAY_TIMEOUT, message)
}

fn proxy_authentication_required() -> Response<BoxBody<Bytes, hyper::Error>> {
    let mut resp = status_response(
        http::StatusCode::PROXY_AUTHENTICATION_REQUIRED,
        "proxy authentication required",
    );
    resp.headers_mut().insert(
        http::header::PROXY_AUTHENTICATE,
        HeaderValue::from_static("Basic realm=\"bubble\""),
    );
    resp
}

fn status_response(
    status: http::StatusCode,
    message: &'static str,
) -> Response<BoxBody<Bytes, hyper::Error>> {
    let mut resp = Response::new(full(message));
    *resp.status_mut() = status;
    resp
}

fn empty() -> BoxBody<Bytes, hyper::Error> {
    Empty::<Bytes>::new()
        .map_err(|never| match never {})
        .boxed()
}

fn full<T: Into<Bytes>>(chunk: T) -> BoxBody<Bytes, hyper::Error> {
    Full::new(chunk.into())
        .map_err(|never| match never {})
        .boxed()
}

async fn connect_tunnel_target(
    addr: &str,
    tunnel_addr: Option<&str>,
) -> std::io::Result<TcpStream> {
    match tunnel_addr {
        Some(tunnel_addr) => {
            let mut s = TcpStream::connect(tunnel_addr).await?;
            let len = u16::try_from(addr.len()).map_err(|_| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "tunnel target address is too long",
                )
            })?;
            s.write_u16(len).await?;
            s.write_all(addr.as_bytes()).await?;

            // Wait for the tunnel server to report whether it connected to the
            // requested target before telling the client CONNECT succeeded.
            let mut status = [0u8; 1];
            s.read_exact(&mut status).await?;
            if status[0] != TUNNEL_STATUS_SUCCESS {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::ConnectionRefused,
                    format!("tunnel server failed to connect to {addr}"),
                ));
            }
            Ok(s)
        }
        None => TcpStream::connect(addr).await,
    }
}

async fn tunnel(
    upgraded: Upgraded,
    mut server: TcpStream,
    idle_timeout: Option<Duration>,
) -> std::io::Result<()> {
    let mut upgraded = TokioIo::new(upgraded);
    crate::proxy::copy_bidirectional_with_idle_timeout(&mut upgraded, &mut server, idle_timeout)
        .await?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(value: &str) -> Result<Authority, &'static str> {
        let authority: Authority = value.parse().map_err(|_| "invalid authority")?;
        validate_authority(authority)
    }

    #[test]
    fn validates_authority_syntax() {
        let authority = parse("example.com").unwrap();
        assert_eq!(authority.host(), "example.com");
        assert_eq!(authority.port_u16(), None);

        let authority = parse("example.com:8080").unwrap();
        assert_eq!(authority.host(), "example.com");
        assert_eq!(authority.port_u16(), Some(8080));

        let authority = parse("[::1]:8080").unwrap();
        assert_eq!(authority.host(), "[::1]");
        assert_eq!(authority.port_u16(), Some(8080));

        for value in [
            "",
            "user@example.com",
            "example.com:abc",
            "example.com:99999",
            "example.com:",
            "example.com:+80",
            ":80",
            "[]",
        ] {
            assert!(parse(value).is_err(), "{value:?} should be rejected");
        }
    }

    #[test]
    fn absolute_form_ignores_host_header() {
        let req = Request::builder()
            .version(http::Version::HTTP_11)
            .uri("http://origin.example:8080/path")
            .header(HOST, "different.example:9090")
            .body(())
            .unwrap();
        let authority = target_authority(&req).unwrap();
        assert_eq!(authority.as_str(), "origin.example:8080");
    }

    #[test]
    fn absolute_form_requires_valid_host_for_http11() {
        let no_host = Request::builder()
            .version(http::Version::HTTP_11)
            .uri("http://origin.example:8080/")
            .body(())
            .unwrap();
        assert!(target_authority(&no_host).is_err());

        let invalid_host = Request::builder()
            .version(http::Version::HTTP_11)
            .uri("http://origin.example:8080/")
            .header(HOST, "user@origin.example")
            .body(())
            .unwrap();
        assert!(target_authority(&invalid_host).is_err());

        let http10 = Request::builder()
            .version(http::Version::HTTP_10)
            .uri("http://origin.example:8080/")
            .body(())
            .unwrap();
        assert_eq!(
            target_authority(&http10).unwrap().as_str(),
            "origin.example:8080"
        );
    }

    #[test]
    fn origin_form_uses_validated_host_header() {
        let req = Request::builder()
            .version(http::Version::HTTP_11)
            .uri("/path")
            .header(HOST, "[::1]:8080")
            .body(())
            .unwrap();
        let authority = target_authority(&req).unwrap();
        assert_eq!(authority.host(), "[::1]");
        assert_eq!(authority.port_u16(), Some(8080));

        let missing = Request::builder()
            .version(http::Version::HTTP_11)
            .uri("/path")
            .body(())
            .unwrap();
        assert!(target_authority(&missing).is_err());

        let multiple = Request::builder()
            .version(http::Version::HTTP_11)
            .uri("/path")
            .header(HOST, "example.com")
            .header(HOST, "example.org")
            .body(())
            .unwrap();
        assert!(target_authority(&multiple).is_err());
    }

    #[test]
    fn connect_requires_authority_form_with_explicit_valid_port() {
        let valid = Request::builder()
            .version(http::Version::HTTP_11)
            .uri("example.com:443")
            .header(HOST, "example.com")
            .body(())
            .unwrap();
        let authority = connect_authority(&valid).unwrap();
        assert_eq!(authority.as_str(), "example.com:443");

        let ipv6 = Request::builder()
            .version(http::Version::HTTP_11)
            .uri("[::1]:443")
            .header(HOST, "[::1]:443")
            .body(())
            .unwrap();
        assert_eq!(connect_authority(&ipv6).unwrap().as_str(), "[::1]:443");

        for target in [
            "example.com",     // missing port
            "example.com:",    // empty port
            "example.com:abc", // non-numeric port
            "example.com:99999",
            "example.com:0",
            "user@example.com:443",
            "http://example.com:443/",
            "/path",
        ] {
            let req = Request::builder()
                .version(http::Version::HTTP_11)
                .uri(target)
                .header(HOST, "example.com")
                .body(())
                .unwrap();
            assert!(
                connect_authority(&req).is_err(),
                "{target:?} should be rejected"
            );
        }

        let missing_host = Request::builder()
            .version(http::Version::HTTP_11)
            .uri("example.com:443")
            .body(())
            .unwrap();
        assert!(connect_authority(&missing_host).is_err());

        let invalid_host = Request::builder()
            .version(http::Version::HTTP_11)
            .uri("example.com:443")
            .header(HOST, "user@example.com")
            .body(())
            .unwrap();
        assert!(connect_authority(&invalid_host).is_err());
    }

    #[test]
    fn strips_hop_by_hop_and_proxy_headers() {
        let mut headers = http::HeaderMap::new();
        headers.insert(HOST, HeaderValue::from_static("origin.example"));
        headers.insert(
            "proxy-authorization",
            HeaderValue::from_static("Basic dXNlcjpwYXNz"),
        );
        headers.insert("proxy-authenticate", HeaderValue::from_static("Basic"));
        headers.insert(
            "proxy-authentication-info",
            HeaderValue::from_static("nextnonce=1"),
        );
        headers.insert("proxy-connection", HeaderValue::from_static("keep-alive"));
        headers.insert("keep-alive", HeaderValue::from_static("timeout=5"));
        headers.insert("te", HeaderValue::from_static("trailers"));
        headers.insert("trailer", HeaderValue::from_static("X-Trailer"));
        headers.insert("transfer-encoding", HeaderValue::from_static("chunked"));
        headers.insert("upgrade", HeaderValue::from_static("websocket"));
        headers.append(
            http::header::CONNECTION,
            HeaderValue::from_static("keep-alive, X-Hop-Secret"),
        );
        headers.append(
            http::header::CONNECTION,
            HeaderValue::from_static("X-Hop-Second"),
        );
        headers.insert("x-hop-secret", HeaderValue::from_static("secret"));
        headers.insert("x-hop-second", HeaderValue::from_static("secret2"));
        headers.insert("x-end-to-end", HeaderValue::from_static("keep"));

        let names = strip_hop_by_hop_headers(&mut headers);

        assert!(headers.get(HOST).is_some());
        assert_eq!(headers.get("x-end-to-end").unwrap(), "keep");

        for name in [
            "connection",
            "proxy-authenticate",
            "proxy-authentication-info",
            "proxy-authorization",
            "proxy-connection",
            "keep-alive",
            "te",
            "trailer",
            "transfer-encoding",
            "upgrade",
            "x-hop-secret",
            "x-hop-second",
        ] {
            assert!(headers.get(name).is_none(), "{name} should be removed");
        }

        for name in ["x-hop-secret", "x-hop-second", "proxy-authorization"] {
            assert!(
                names.contains(&HeaderName::from_static(name)),
                "{name} should be in the trailer strip list"
            );
        }
    }

    #[test]
    fn connection_can_name_host() {
        let mut headers = http::HeaderMap::new();
        headers.insert(HOST, HeaderValue::from_static("origin.example"));
        headers.insert(http::header::CONNECTION, HeaderValue::from_static("Host"));

        let names = strip_hop_by_hop_headers(&mut headers);

        assert!(headers.get(HOST).is_none());
        assert!(names.contains(&HOST));
    }

    #[test]
    fn applies_max_forwards_for_options_and_trace() {
        let mut req = Request::builder()
            .method(Method::OPTIONS)
            .uri("http://example.com/")
            .header(http::header::MAX_FORWARDS, "0")
            .body(())
            .unwrap();
        assert_eq!(
            apply_max_forwards(&mut req),
            Ok(MaxForwardsAction::RespondAsFinal)
        );
        assert_eq!(req.headers().get(http::header::MAX_FORWARDS).unwrap(), "0");

        let mut req = Request::builder()
            .method(Method::OPTIONS)
            .uri("http://example.com/")
            .header(http::header::MAX_FORWARDS, "2")
            .body(())
            .unwrap();
        assert_eq!(apply_max_forwards(&mut req), Ok(MaxForwardsAction::Forward));
        assert_eq!(req.headers().get(http::header::MAX_FORWARDS).unwrap(), "1");

        let mut req = Request::builder()
            .method(Method::TRACE)
            .uri("http://example.com/")
            .header(http::header::MAX_FORWARDS, "1")
            .body(())
            .unwrap();
        assert_eq!(apply_max_forwards(&mut req), Ok(MaxForwardsAction::Forward));
        assert_eq!(req.headers().get(http::header::MAX_FORWARDS).unwrap(), "0");

        // Max-Forwards only applies to TRACE and OPTIONS; it MAY be ignored
        // for other methods.
        let mut req = Request::builder()
            .method(Method::GET)
            .uri("http://example.com/")
            .header(http::header::MAX_FORWARDS, "0")
            .body(())
            .unwrap();
        assert_eq!(apply_max_forwards(&mut req), Ok(MaxForwardsAction::Forward));
        assert_eq!(req.headers().get(http::header::MAX_FORWARDS).unwrap(), "0");

        let mut req = Request::builder()
            .method(Method::OPTIONS)
            .uri("http://example.com/")
            .header(http::header::MAX_FORWARDS, "abc")
            .body(())
            .unwrap();
        assert!(apply_max_forwards(&mut req).is_err());

        let mut req = Request::builder()
            .method(Method::OPTIONS)
            .uri("http://example.com/")
            .header(http::header::MAX_FORWARDS, "0")
            .header(http::header::MAX_FORWARDS, "0")
            .body(())
            .unwrap();
        assert!(apply_max_forwards(&mut req).is_err());
    }

    #[test]
    fn final_recipient_options_and_trace_responses() {
        let req = Request::builder()
            .method(Method::OPTIONS)
            .uri("http://example.com/")
            .body(())
            .unwrap();
        let resp = final_recipient_response(&req);
        assert_eq!(resp.status(), http::StatusCode::OK);
        assert!(resp.headers().contains_key(http::header::ALLOW));
    }

    #[tokio::test]
    async fn final_recipient_trace_excludes_sensitive_headers() {
        let req = Request::builder()
            .method(Method::TRACE)
            .uri("http://example.com/")
            .header("authorization", "Bearer secret-token")
            .header("proxy-authorization", "Basic c2VjcmV0")
            .header("cookie", "session=secret")
            .header("x-test", "ok")
            .body(())
            .unwrap();
        let resp = trace_response(&req);
        assert_eq!(
            resp.headers().get(http::header::CONTENT_TYPE).unwrap(),
            "message/http"
        );
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        let text = String::from_utf8(body.to_vec()).unwrap();
        assert!(text.starts_with("TRACE http://example.com/ HTTP/1.1\r\n"));
        assert!(text.contains("x-test: ok\r\n"));
        assert!(!text.contains("secret"));
        assert!(!text.contains("authorization"));
        assert!(!text.contains("cookie"));
    }
}
