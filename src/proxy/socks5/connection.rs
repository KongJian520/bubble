use std::io::ErrorKind;
use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::{Context, anyhow, bail, ensure};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{self, TcpSocket, TcpStream},
};
use tracing::{debug, info, warn};

use super::super::Config;
use super::util;
use crate::auth::Authenticator;

const VERSION: u8 = 0x05;
const CMD_CONNECT: u8 = 0x01;
const ATYP_IP_V4_ADDR: u8 = 0x01;
const ATYP_DOMAINNAME: u8 = 0x03;
const ATYP_IP_V6_ADDR: u8 = 0x04;

// RFC 1928, "Requests": authentication method values.
const METHOD_NO_AUTHENTICATION_REQUIRED: u8 = 0x00;
const METHOD_USERNAME_PASSWORD: u8 = 0x02;
const METHOD_NO_ACCEPTABLE_METHODS: u8 = 0xff;

// RFC 1928, "Replies": REP reply field values.
const REP_SUCCEEDED: u8 = 0x00;
const REP_GENERAL_FAILURE: u8 = 0x01;
const REP_CONNECTION_NOT_ALLOWED: u8 = 0x02;
const REP_NETWORK_UNREACHABLE: u8 = 0x03;
const REP_HOST_UNREACHABLE: u8 = 0x04;
const REP_CONNECTION_REFUSED: u8 = 0x05;
const REP_TTL_EXPIRED: u8 = 0x06;
const REP_COMMAND_NOT_SUPPORTED: u8 = 0x07;
const REP_ADDRESS_TYPE_NOT_SUPPORTED: u8 = 0x08;

pub async fn process(
    mut socket: TcpStream,
    config: Config,
    authenticator: Option<Arc<Authenticator>>,
) {
    let addrs = util::tcp_stream_addrs(&socket, false);
    // debug!("{}: new connection", addrs);

    match handle(&mut socket, config, authenticator.as_deref()).await {
        Err(e) => warn!("{addrs} - error: {e:?}"),
        Ok((tx, rx)) => info!("{} - sent: {tx}, received: {rx}", addrs),
    }
}

async fn handle(
    socket: &mut TcpStream,
    config: Config,
    authenticator: Option<&Authenticator>,
) -> anyhow::Result<(u64, u64)> {
    match tokio::time::timeout(
        config.handshake_timeout,
        authenticate(socket, authenticator),
    )
    .await
    {
        Ok(result) => result.context("authenticate")?,
        Err(_) => anyhow::bail!(
            "SOCKS5 authentication timed out after {:?}",
            config.handshake_timeout
        ),
    }

    let mut socket2 = connect(socket, config).await?;

    let r = crate::proxy::copy_bidirectional_with_idle_timeout(
        socket,
        &mut socket2,
        config.idle_timeout,
    )
    .await
    .context("io::copy_bidirectional")?;

    Ok(r)
}

async fn authenticate(
    socket: &mut TcpStream,
    authenticator: Option<&Authenticator>,
) -> anyhow::Result<()> {
    // RFC 1928 Section 3: client sends VER, NMETHODS, METHODS; server replies
    // VER, METHOD (or X'FF' if none acceptable).

    // +----+----------+----------+
    // |VER | NMETHODS | METHODS  |
    // +----+----------+----------+
    // | 1  |    1     | 1 to 255 |
    // +----+----------+----------+

    let mut buf = [0; 255];

    socket
        .read_exact(&mut buf[..2])
        .await
        .context("authenticate read ver/nmethods")?;

    ensure!(
        buf[0] == VERSION,
        "authenticate: invalid version: {}",
        buf[0]
    );

    let nmethods = buf[1] as usize;
    let methods = &mut buf[..nmethods];
    socket
        .read_exact(methods)
        .await
        .context("authenticate read methods")?;

    debug!(
        "{} - methods - {:?}",
        util::tcp_stream_addrs(socket, false),
        methods
            .iter()
            .map(|v| util::authentication_method_name(*v))
            .collect::<Vec<_>>()
    );

    // +----+--------+
    // |VER | METHOD |
    // +----+--------+
    // | 1  |   1    |
    // +----+--------+

    let selected_method = match authenticator {
        // Authentication is configured: require RFC 1929 username/password.
        Some(_) if methods.contains(&METHOD_USERNAME_PASSWORD) => METHOD_USERNAME_PASSWORD,
        // No authentication configured: use NO AUTHENTICATION REQUIRED.
        None if methods.contains(&METHOD_NO_AUTHENTICATION_REQUIRED) => {
            METHOD_NO_AUTHENTICATION_REQUIRED
        }
        _ => {
            socket
                .write_all(&[VERSION, METHOD_NO_ACCEPTABLE_METHODS])
                .await
                .context("authenticate write NO_ACCEPTABLE_METHODS")?;
            bail!("no acceptable SOCKS5 authentication method");
        }
    };

    socket
        .write_all(&[VERSION, selected_method])
        .await
        .with_context(|| format!("authenticate write selected method {selected_method:#04x}"))?;

    if let Some(authenticator) = authenticator {
        authenticate_username_password(socket, authenticator).await?;
    }

    Ok(())
}

async fn authenticate_username_password(
    socket: &mut TcpStream,
    authenticator: &Authenticator,
) -> anyhow::Result<()> {
    // RFC 1929: Username/Password Authentication for SOCKS V5

    // +----+------+----------+------+----------+
    // |VER | ULEN |  UNAME   | PLEN |  PASSWD  |
    // +----+------+----------+------+----------+
    // | 1  |  1   | 1 to 255 |  1   | 1 to 255 |
    // +----+------+----------+------+----------+

    // +----+--------+
    // |VER | STATUS |
    // +----+--------+
    // | 1  |   1    |
    // +----+--------+

    const AUTH_VERSION: u8 = 0x01;
    const STATUS_SUCCESS: u8 = 0x00;
    const STATUS_FAILURE: u8 = 0x01;

    let mut header = [0u8; 2];
    socket
        .read_exact(&mut header)
        .await
        .context("RFC 1929 read version/username length")?;

    ensure!(
        header[0] == AUTH_VERSION,
        "RFC 1929 invalid authentication version: {}",
        header[0]
    );
    let ulen = header[1] as usize;
    ensure!(ulen > 0, "RFC 1929 empty username");

    let mut uname = vec![0u8; ulen];
    socket
        .read_exact(&mut uname)
        .await
        .context("RFC 1929 read username")?;

    let plen = socket
        .read_u8()
        .await
        .context("RFC 1929 read password length")? as usize;
    ensure!(plen > 0, "RFC 1929 empty password");

    let mut passwd = vec![0; plen];
    socket
        .read_exact(&mut passwd)
        .await
        .context("RFC 1929 read password")?;

    let verified = match (std::str::from_utf8(&uname), std::str::from_utf8(&passwd)) {
        (Ok(username), Ok(password)) => authenticator.verify(username, password),
        _ => false,
    };
    let status = if verified {
        STATUS_SUCCESS
    } else {
        STATUS_FAILURE
    };

    socket
        .write_all(&[AUTH_VERSION, status])
        .await
        .context("RFC 1929 write authentication reply")?;

    if !verified {
        bail!("SOCKS5 username/password authentication failed");
    }

    Ok(())
}

async fn connect(socket: &mut TcpStream, config: Config) -> anyhow::Result<TcpStream> {
    match connect_target(socket, config).await {
        Ok((socket2, local_addr)) => {
            write_reply(socket, REP_SUCCEEDED, Some(local_addr))
                .await
                .context("connect: write reply")?;

            debug!(
                "{} - {}",
                util::tcp_stream_addrs(socket, false),
                util::tcp_stream_addrs(&socket2, true)
            );

            Ok(socket2)
        }
        Err(err) => {
            if let Some(rep) = err.rep
                && let Err(e) = write_reply(socket, rep, None).await
            {
                warn!("connect: failed to write error reply: {e:?}");
            }
            Err(err.source)
        }
    }
}

struct ConnectError {
    /// RFC 1928 REP value to send to the client, when a reply is meaningful.
    /// `None` is used when the client failed to send a complete request
    /// (I/O error), so there is no usable request to reply to.
    rep: Option<u8>,
    source: anyhow::Error,
}

impl ConnectError {
    fn with_reply(rep: u8, source: anyhow::Error) -> Self {
        Self {
            rep: Some(rep),
            source,
        }
    }

    fn without_reply(source: anyhow::Error) -> Self {
        Self { rep: None, source }
    }
}

#[derive(Debug)]
enum Destination {
    Addr(SocketAddr),
    Domain(String, u16),
}

async fn connect_target(
    socket: &mut TcpStream,
    config: Config,
) -> Result<(TcpStream, SocketAddr), ConnectError> {
    let dst =
        match tokio::time::timeout(config.handshake_timeout, read_connect_request(socket)).await {
            Ok(result) => result?,
            Err(_) => {
                return Err(ConnectError::with_reply(
                    REP_GENERAL_FAILURE,
                    anyhow!(
                        "SOCKS5 request read timed out after {:?}",
                        config.handshake_timeout
                    ),
                ));
            }
        };

    match tokio::time::timeout(config.connect_timeout, dial_target(dst)).await {
        Ok(result) => result,
        Err(_) => Err(ConnectError::with_reply(
            REP_TTL_EXPIRED,
            anyhow!(
                "SOCKS5 upstream connect timed out after {:?}",
                config.connect_timeout
            ),
        )),
    }
}

async fn read_connect_request(socket: &mut TcpStream) -> Result<Destination, ConnectError> {
    // TODO minimize the number of system calls

    // +----+-----+-------+------+----------+----------+
    // |VER | CMD |  RSV  | ATYP | DST.ADDR | DST.PORT |
    // +----+-----+-------+------+----------+----------+
    // | 1  |  1  | X'00' |  1   | Variable |    2     |
    // +----+-----+-------+------+----------+----------+

    let mut buf = [0; 255];

    socket
        .read_exact(&mut buf[..4])
        .await
        .context("connect: read basics")
        .map_err(ConnectError::without_reply)?;

    if buf[0] != VERSION {
        return Err(ConnectError::with_reply(
            REP_GENERAL_FAILURE,
            anyhow!("connect: invalid VERSION: {}", buf[0]),
        ));
    }
    if buf[1] != CMD_CONNECT {
        // RFC 1928, "Replies": X'07' Command not supported.
        return Err(ConnectError::with_reply(
            REP_COMMAND_NOT_SUPPORTED,
            anyhow!("connect: invalid CMD: {}", buf[1]),
        ));
    }
    if buf[2] != 0x00 {
        return Err(ConnectError::with_reply(
            REP_GENERAL_FAILURE,
            anyhow!("connect: invalid RSV: {}", buf[2]),
        ));
    }

    let dst = match buf[3] {
        ATYP_IP_V4_ADDR => {
            let mut ip = [0; 4];
            socket
                .read_exact(&mut ip)
                .await
                .context("connect: read ipv4 addr")
                .map_err(ConnectError::without_reply)?;

            let port = socket
                .read_u16()
                .await
                .context("connect: read ipv4 port")
                .map_err(ConnectError::without_reply)?;
            let addr = (ip, port).into();
            debug!(
                "{} - connect to: {}",
                util::tcp_stream_addrs(socket, false),
                addr
            );
            Destination::Addr(addr)
        }

        ATYP_IP_V6_ADDR => {
            let mut ip = [0; 16];
            socket
                .read_exact(&mut ip)
                .await
                .context("connect: read ipv6 addr")
                .map_err(ConnectError::without_reply)?;

            let port = socket
                .read_u16()
                .await
                .context("connect: read ipv6 port")
                .map_err(ConnectError::without_reply)?;
            let addr = (ip, port).into();
            debug!(
                "{} - connect to: {}",
                util::tcp_stream_addrs(socket, false),
                addr
            );
            Destination::Addr(addr)
        }

        ATYP_DOMAINNAME => {
            let n = socket
                .read_u8()
                .await
                .context("connect: read domainname length")
                .map_err(ConnectError::without_reply)? as usize;

            let domain_name = &mut buf[..n];

            socket
                .read_exact(domain_name)
                .await
                .context("connect: read domainname")
                .map_err(ConnectError::without_reply)?;

            let domain_name = std::str::from_utf8(domain_name)
                .context("connect: str::from_utf8(domain_name)")
                .map_err(|e| ConnectError::with_reply(REP_HOST_UNREACHABLE, e))?;

            let port = socket
                .read_u16()
                .await
                .context("connect: read domain_name port")
                .map_err(ConnectError::without_reply)?;

            debug!(
                "{} - connect to: {}:{}",
                util::tcp_stream_addrs(socket, false),
                domain_name,
                port
            );

            Destination::Domain(domain_name.to_string(), port)
        }

        _ => {
            // RFC 1928, "Replies": X'08' Address type not supported.
            return Err(ConnectError::with_reply(
                REP_ADDRESS_TYPE_NOT_SUPPORTED,
                anyhow!("connect: invalid ATYP: {}", buf[3]),
            ));
        }
    };

    Ok(dst)
}

async fn dial_target(dst: Destination) -> Result<(TcpStream, SocketAddr), ConnectError> {
    let dst_addr = match dst {
        Destination::Addr(addr) => addr,
        Destination::Domain(domain_name, port) => {
            let iter = net::lookup_host((domain_name.as_str(), port))
                .await
                .context("connect: lookup_host")
                .map_err(|e| ConnectError::with_reply(REP_HOST_UNREACHABLE, e))?;

            let mut addr = None;
            for a in iter {
                addr = Some(a);
                if a.is_ipv4() {
                    break;
                }
            }
            addr.ok_or_else(|| anyhow!("connect: lookup_host: empty: {}:{}", domain_name, port))
                .map_err(|e| ConnectError::with_reply(REP_HOST_UNREACHABLE, e))?
        }
    };

    let socket2 = match dst_addr {
        SocketAddr::V4(_) => TcpSocket::new_v4()
            .context("connect: TcpSocket::new_v4")
            .map_err(|e| ConnectError::with_reply(REP_GENERAL_FAILURE, e))?,
        SocketAddr::V6(_) => TcpSocket::new_v6()
            .context("connect: TcpSocket::new_v6")
            .map_err(|e| ConnectError::with_reply(REP_GENERAL_FAILURE, e))?,
    };

    {
        // TODO
        // let mut local_addr = socket.local_addr().context("connect: socket.local_addr")?;
        // if dst_addr.is_ipv4() && local_addr.is_ipv4() || dst_addr.is_ipv6() && local_addr.is_ipv6()
        // {
        //     local_addr.set_port(0);
        //     socket2.bind(local_addr).context("connect: socket2.bind")?;
        // }
    }

    let socket2 = match socket2.connect(dst_addr).await {
        Ok(socket2) => socket2,
        Err(err) => {
            let rep = rep_for_connect_error(&err);
            return Err(ConnectError::with_reply(
                rep,
                anyhow::Error::new(err).context("connect: socket2.connect"),
            ));
        }
    };

    let local_addr = socket2
        .local_addr()
        .context("connect: socket2.local_addr")
        .map_err(|e| ConnectError::with_reply(REP_GENERAL_FAILURE, e))?;

    Ok((socket2, local_addr))
}

/// Encode a SOCKS5 reply.
///
/// RFC 1928 (SOCKS Protocol Version 5), "Replies":
///
/// ```text
/// +----+-----+-------+------+----------+----------+
/// |VER | REP |  RSV  | ATYP | BND.ADDR | BND.PORT |
/// +----+-----+-------+------+----------+----------+
/// | 1  |  1  | X'00' |  1   | Variable |    2     |
/// +----+-----+-------+------+----------+----------+
///
///   o  REP    Reply field:
///      o  X'00' succeeded
///      o  X'01' general SOCKS server failure
///      o  X'02' connection not allowed by ruleset
///      o  X'03' Network unreachable
///      o  X'04' Host unreachable
///      o  X'05' Connection refused
///      o  X'06' TTL expired
///      o  X'07' Command not supported
///      o  X'08' Address type not supported
///      o  X'09' to X'FF' unassigned
///
///   o  BND.PORT       server bound port in network octet order
/// ```
///
/// When `bnd_addr` is `None` (failure replies), ATYP is IPv4 and
/// BND.ADDR/BND.PORT are all zero.
///
/// `BND.PORT` MUST be written in network byte order (big-endian). Do not use
/// `to_ne_bytes()` here: on little-endian hosts it swaps the two port bytes,
/// so a conforming client would decode the wrong port.
fn encode_reply(rep: u8, bnd_addr: Option<SocketAddr>) -> ([u8; 22], usize) {
    let mut buf = [0u8; 22];
    buf[0] = VERSION;
    buf[1] = rep;
    buf[2] = 0x00;

    match bnd_addr {
        Some(SocketAddr::V4(a)) => {
            let ip = a.ip().octets();
            // RFC 1928: BND.PORT is in network octet order.
            let port = a.port().to_be_bytes();

            buf[3] = ATYP_IP_V4_ADDR;
            buf[4..8].copy_from_slice(&ip);
            buf[8..10].copy_from_slice(&port);
            (buf, 10)
        }

        Some(SocketAddr::V6(a)) => {
            let ip = a.ip().octets();
            // RFC 1928: BND.PORT is in network octet order.
            let port = a.port().to_be_bytes();

            buf[3] = ATYP_IP_V6_ADDR;
            buf[4..20].copy_from_slice(&ip);
            buf[20..22].copy_from_slice(&port);
            (buf, 22)
        }

        None => {
            buf[3] = ATYP_IP_V4_ADDR;
            (buf, 10)
        }
    }
}

async fn write_reply(
    socket: &mut TcpStream,
    rep: u8,
    bnd_addr: Option<SocketAddr>,
) -> anyhow::Result<()> {
    let (buf, len) = encode_reply(rep, bnd_addr);
    socket
        .write_all(&buf[..len])
        .await
        .context("connect: write reply")?;
    Ok(())
}

/// Map an upstream connect error to an RFC 1928 REP reply field value.
fn rep_for_connect_error(err: &std::io::Error) -> u8 {
    match err.kind() {
        ErrorKind::ConnectionRefused => REP_CONNECTION_REFUSED,
        ErrorKind::NetworkUnreachable => REP_NETWORK_UNREACHABLE,
        ErrorKind::HostUnreachable => REP_HOST_UNREACHABLE,
        ErrorKind::TimedOut => REP_TTL_EXPIRED,
        ErrorKind::PermissionDenied => REP_CONNECTION_NOT_ALLOWED,
        _ => REP_GENERAL_FAILURE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    #[test]
    fn connect_reply_encodes_bnd_port_in_network_byte_order() {
        // 0x306e distinguishes big-endian (30 6e) from little-endian (6e 30).
        let port = 0x306e;

        let (reply, len) = encode_reply(
            REP_SUCCEEDED,
            Some(SocketAddr::from((Ipv4Addr::new(127, 0, 0, 1), port))),
        );
        assert_eq!(len, 10);
        assert_eq!(
            &reply[..len],
            &[0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, 0x30, 0x6e]
        );

        let (reply, len) = encode_reply(
            REP_SUCCEEDED,
            Some(SocketAddr::from((Ipv6Addr::LOCALHOST, port))),
        );
        assert_eq!(len, 22);
        assert_eq!(&reply[0..4], &[0x05, 0x00, 0x00, 0x04]);
        assert_eq!(&reply[4..20], &Ipv6Addr::LOCALHOST.octets());
        assert_eq!(&reply[20..22], &[0x30, 0x6e]);
    }

    #[test]
    fn failure_replies_encode_rep_with_zero_bound_address() {
        for rep in [
            REP_GENERAL_FAILURE,
            REP_CONNECTION_NOT_ALLOWED,
            REP_NETWORK_UNREACHABLE,
            REP_HOST_UNREACHABLE,
            REP_CONNECTION_REFUSED,
            REP_TTL_EXPIRED,
            REP_COMMAND_NOT_SUPPORTED,
            REP_ADDRESS_TYPE_NOT_SUPPORTED,
        ] {
            let (reply, len) = encode_reply(rep, None);
            assert_eq!(len, 10);
            assert_eq!(
                &reply[..len],
                &[VERSION, rep, 0x00, ATYP_IP_V4_ADDR, 0, 0, 0, 0, 0, 0]
            );
        }
    }

    #[test]
    fn maps_connect_errors_to_rep() {
        assert_eq!(
            rep_for_connect_error(&std::io::Error::from(ErrorKind::ConnectionRefused)),
            REP_CONNECTION_REFUSED
        );
        assert_eq!(
            rep_for_connect_error(&std::io::Error::from(ErrorKind::NetworkUnreachable)),
            REP_NETWORK_UNREACHABLE
        );
        assert_eq!(
            rep_for_connect_error(&std::io::Error::from(ErrorKind::HostUnreachable)),
            REP_HOST_UNREACHABLE
        );
        assert_eq!(
            rep_for_connect_error(&std::io::Error::from(ErrorKind::TimedOut)),
            REP_TTL_EXPIRED
        );
        assert_eq!(
            rep_for_connect_error(&std::io::Error::from(ErrorKind::PermissionDenied)),
            REP_CONNECTION_NOT_ALLOWED
        );
        assert_eq!(
            rep_for_connect_error(&std::io::Error::from(ErrorKind::Other)),
            REP_GENERAL_FAILURE
        );
    }
}
