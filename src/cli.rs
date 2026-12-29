use std::net::IpAddr;
use std::time::Duration;

use clap::Parser;
use tracing::debug;

mod help;

#[derive(Parser, Debug)]
#[command(version, about, before_help = help::BEFORE, after_help = help::AFTER)]
pub struct Cli {
    #[command(flatten)]
    pub proxy: Proxy,

    #[command(flatten)]
    pub limits: Limits,
    // #[command(flatten)]
    // pub auth: Auth,
}

#[derive(clap::Args, Debug, Clone)]
pub struct Limits {
    /// Timeout in seconds for SOCKS5/Tunnel handshake reads and HTTP request headers
    #[arg(long, value_name = "SECONDS", default_value = "10", value_parser = parse_seconds)]
    pub handshake_timeout: Duration,

    /// Timeout in seconds for DNS resolution and connecting to an upstream server
    #[arg(long, value_name = "SECONDS", default_value = "10", value_parser = parse_seconds)]
    pub connect_timeout: Duration,

    /// Timeout in seconds for waiting for an upstream HTTP response
    #[arg(long, value_name = "SECONDS", default_value = "30", value_parser = parse_seconds)]
    pub response_timeout: Duration,

    /// Maximum number of concurrent connections accepted by each proxy service
    #[arg(long, value_name = "COUNT", default_value = "1024", value_parser = parse_max_connections)]
    pub max_connections: usize,
}

fn parse_seconds(value: &str) -> Result<Duration, String> {
    let seconds: u64 = value
        .parse()
        .map_err(|_| format!("invalid number of seconds: {value}"))?;
    if seconds == 0 {
        return Err("timeout must be greater than 0 seconds".to_string());
    }
    Ok(Duration::from_secs(seconds))
}

fn parse_max_connections(value: &str) -> Result<usize, String> {
    let count: usize = value
        .parse()
        .map_err(|_| format!("invalid connection count: {value}"))?;
    if count == 0 {
        return Err("max connections must be greater than 0".to_string());
    }
    Ok(count)
}

#[derive(clap::Args, Debug)]
#[group(required = true, args = ["socks5", "http", "tunnel"])]
pub struct Proxy {
    #[command(flatten)]
    pub socks5: Socks5,

    #[command(flatten)]
    pub http: Http,

    #[command(flatten)]
    pub tunnel: Tunnel,
}

#[derive(clap::Args, Debug)]
pub struct Socks5 {
    /// Start the socks5 proxy server on the <socks5-ip>:<socks5-port> address
    #[arg(id = "socks5", long)]
    pub enabled: bool,

    /// Specify the IP address for the socks5 proxy server to listen on
    #[arg(id = "socks5-ip", long, value_name = "IP", default_value = "0.0.0.0")]
    pub ip: IpAddr,

    /// Specify the port number for the socks5 proxy server to listen on
    #[arg(id = "socks5-port", long, value_name = "PORT", default_value_t = 1080)]
    pub port: u16,
}

#[derive(clap::Args, Debug)]
pub struct Http {
    /// Start the http proxy server on the <http-ip>:<http-port> address
    #[arg(id = "http", long)]
    pub enabled: bool,

    /// Specify the IP address for the http proxy server to listen on
    #[arg(id = "http-ip", long, value_name = "IP", default_value = "0.0.0.0")]
    pub ip: IpAddr,

    /// Specify the port number for the http proxy server to listen on
    #[arg(id = "http-port", long, value_name = "PORT", default_value_t = 1081)]
    pub port: u16,

    /// Specify the tunnel server address for the http proxy server to forward requests to
    #[arg(id = "http-tunnel-addr", long, value_name = "ADDR")]
    pub tunnel_addr: Option<String>,
}

#[derive(clap::Args, Debug)]
pub struct Tunnel {
    /// Start the tunnel server on the <tunnel-ip>:<tunnel-port> address
    #[arg(id = "tunnel", long)]
    pub enabled: bool,

    /// Specify the IP address for the tunnel server to listen on
    #[arg(id = "tunnel-ip", long, value_name = "IP", default_value = "0.0.0.0")]
    pub ip: IpAddr,

    /// Specify the port number for the tunnel server to listen on
    #[arg(id = "tunnel-port", long, value_name = "PORT", default_value_t = 1082)]
    pub port: u16,
}

#[derive(clap::Args, Debug)]
pub struct Auth {
    /// Whether an authentication is required to access this proxy server
    #[arg(long)]
    pub auth_required: bool,

    /// The file containing the valid users
    #[arg(long)]
    pub auth_users: Option<String>,
}

pub fn parse() -> Cli {
    let cli = Cli::parse();
    debug!("{:#?}", cli);
    cli
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn parses_listen_ip_addresses() {
        let cli = Cli::try_parse_from([
            "bubble",
            "--socks5",
            "--socks5-ip=::1",
            "--socks5-port=11080",
        ])
        .unwrap();
        assert!(cli.proxy.socks5.enabled);
        assert_eq!(cli.proxy.socks5.ip, "::1".parse::<IpAddr>().unwrap());
        assert_eq!(cli.proxy.socks5.port, 11080);

        let cli = Cli::try_parse_from(["bubble", "--http"]).unwrap();
        assert!(cli.proxy.http.enabled);
        assert_eq!(cli.proxy.http.ip, "0.0.0.0".parse::<IpAddr>().unwrap());
        assert_eq!(cli.proxy.http.port, 1081);

        let cli = Cli::try_parse_from(["bubble", "--tunnel"]).unwrap();
        assert!(cli.proxy.tunnel.enabled);
        assert_eq!(cli.proxy.tunnel.ip, "0.0.0.0".parse::<IpAddr>().unwrap());
        assert_eq!(cli.proxy.tunnel.port, 1082);
    }

    #[test]
    fn rejects_invalid_listen_ip_address() {
        assert!(Cli::try_parse_from(["bubble", "--socks5", "--socks5-ip=not-an-ip"]).is_err());
        assert!(Cli::try_parse_from(["bubble", "--http", "--http-ip=not-an-ip"]).is_err());
        assert!(Cli::try_parse_from(["bubble", "--tunnel", "--tunnel-ip=not-an-ip"]).is_err());
    }

    #[test]
    fn parses_default_and_custom_limits() {
        let cli = Cli::try_parse_from(["bubble", "--socks5"]).unwrap();
        assert_eq!(cli.limits.handshake_timeout, Duration::from_secs(10));
        assert_eq!(cli.limits.connect_timeout, Duration::from_secs(10));
        assert_eq!(cli.limits.response_timeout, Duration::from_secs(30));
        assert_eq!(cli.limits.max_connections, 1024);

        let cli = Cli::try_parse_from([
            "bubble",
            "--socks5",
            "--handshake-timeout=2",
            "--connect-timeout=3",
            "--response-timeout=4",
            "--max-connections=5",
        ])
        .unwrap();
        assert_eq!(cli.limits.handshake_timeout, Duration::from_secs(2));
        assert_eq!(cli.limits.connect_timeout, Duration::from_secs(3));
        assert_eq!(cli.limits.response_timeout, Duration::from_secs(4));
        assert_eq!(cli.limits.max_connections, 5);
    }

    #[test]
    fn rejects_invalid_limits() {
        for args in [
            ["bubble", "--socks5", "--handshake-timeout=0"],
            ["bubble", "--socks5", "--connect-timeout=0"],
            ["bubble", "--socks5", "--response-timeout=0"],
            ["bubble", "--socks5", "--max-connections=0"],
            ["bubble", "--socks5", "--handshake-timeout=abc"],
            ["bubble", "--socks5", "--max-connections=abc"],
        ] {
            assert!(
                Cli::try_parse_from(args).is_err(),
                "{args:?} should be rejected"
            );
        }
    }
}
