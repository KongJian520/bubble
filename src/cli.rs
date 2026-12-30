use std::{
    net::{IpAddr, Ipv4Addr},
    path::Path,
    time::Duration,
};

use anyhow::{Context, bail};
use clap::Parser;
use serde::Deserialize;
use tracing::debug;

mod help;

pub const DEFAULT_SOCKS5_PORT: u16 = 1080;
pub const DEFAULT_HTTP_PORT: u16 = 1081;
pub const DEFAULT_TUNNEL_PORT: u16 = 1082;
pub const DEFAULT_HANDSHAKE_TIMEOUT_SECS: u64 = 10;
pub const DEFAULT_CONNECT_TIMEOUT_SECS: u64 = 10;
pub const DEFAULT_RESPONSE_TIMEOUT_SECS: u64 = 30;
pub const DEFAULT_MAX_CONNECTIONS: usize = 1024;

#[derive(Parser, Debug)]
#[command(version, about, before_help = help::BEFORE, after_help = help::AFTER)]
pub struct Cli {
    /// Start from a TOML configuration file. Explicit command-line options override values from the file
    #[arg(long, value_name = "FILE")]
    pub config: Option<std::path::PathBuf>,

    #[command(flatten)]
    pub proxy: ProxyArgs,

    #[command(flatten)]
    pub limits: LimitsArgs,
}

#[derive(clap::Args, Debug, Default)]
pub struct ProxyArgs {
    #[command(flatten)]
    pub socks5: Socks5Args,

    #[command(flatten)]
    pub http: HttpArgs,

    #[command(flatten)]
    pub tunnel: TunnelArgs,
}

#[derive(clap::Args, Debug, Default)]
pub struct Socks5Args {
    /// Start the socks5 proxy server on the <socks5-ip>:<socks5-port> address
    #[arg(id = "socks5", long)]
    pub enabled: bool,

    /// Specify the IP address for the socks5 proxy server to listen on [default: 0.0.0.0]
    #[arg(id = "socks5-ip", long, value_name = "IP")]
    pub ip: Option<IpAddr>,

    /// Specify the port number for the socks5 proxy server to listen on [default: 1080]
    #[arg(id = "socks5-port", long, value_name = "PORT")]
    pub port: Option<u16>,
}

#[derive(clap::Args, Debug, Default)]
pub struct HttpArgs {
    /// Start the http proxy server on the <http-ip>:<http-port> address
    #[arg(id = "http", long)]
    pub enabled: bool,

    /// Specify the IP address for the http proxy server to listen on [default: 0.0.0.0]
    #[arg(id = "http-ip", long, value_name = "IP")]
    pub ip: Option<IpAddr>,

    /// Specify the port number for the http proxy server to listen on [default: 1081]
    #[arg(id = "http-port", long, value_name = "PORT")]
    pub port: Option<u16>,

    /// Specify the tunnel server address for the http proxy server to forward requests to
    #[arg(id = "http-tunnel-addr", long, value_name = "ADDR")]
    pub tunnel_addr: Option<String>,
}

#[derive(clap::Args, Debug, Default)]
pub struct TunnelArgs {
    /// Start the tunnel server on the <tunnel-ip>:<tunnel-port> address
    #[arg(id = "tunnel", long)]
    pub enabled: bool,

    /// Specify the IP address for the tunnel server to listen on [default: 0.0.0.0]
    #[arg(id = "tunnel-ip", long, value_name = "IP")]
    pub ip: Option<IpAddr>,

    /// Specify the port number for the tunnel server to listen on [default: 1082]
    #[arg(id = "tunnel-port", long, value_name = "PORT")]
    pub port: Option<u16>,
}

#[derive(clap::Args, Debug, Default)]
pub struct LimitsArgs {
    /// Timeout in seconds for SOCKS5/Tunnel handshake reads and HTTP request headers [default: 10]
    #[arg(long, value_name = "SECONDS", value_parser = parse_positive_u64)]
    pub handshake_timeout: Option<u64>,

    /// Timeout in seconds for DNS resolution and connecting to an upstream server [default: 10]
    #[arg(long, value_name = "SECONDS", value_parser = parse_positive_u64)]
    pub connect_timeout: Option<u64>,

    /// Timeout in seconds for waiting for an upstream HTTP response [default: 30]
    #[arg(long, value_name = "SECONDS", value_parser = parse_positive_u64)]
    pub response_timeout: Option<u64>,

    /// Maximum number of concurrent connections accepted by each proxy service [default: 1024]
    #[arg(long, value_name = "COUNT", value_parser = parse_positive_usize)]
    pub max_connections: Option<usize>,
}

fn parse_positive_u64(value: &str) -> Result<u64, String> {
    let number: u64 = value
        .parse()
        .map_err(|_| format!("invalid number of seconds: {value}"))?;
    if number == 0 {
        return Err("timeout must be greater than 0 seconds".to_string());
    }
    Ok(number)
}

fn parse_positive_usize(value: &str) -> Result<usize, String> {
    let number: usize = value
        .parse()
        .map_err(|_| format!("invalid connection count: {value}"))?;
    if number == 0 {
        return Err("max connections must be greater than 0".to_string());
    }
    Ok(number)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppConfig {
    pub socks5: Socks5Config,
    pub http: HttpConfig,
    pub tunnel: TunnelConfig,
    pub limits: LimitsConfig,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Socks5Config {
    pub enabled: bool,
    pub ip: IpAddr,
    pub port: u16,
}

impl Default for Socks5Config {
    fn default() -> Self {
        Self {
            enabled: false,
            ip: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            port: DEFAULT_SOCKS5_PORT,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpConfig {
    pub enabled: bool,
    pub ip: IpAddr,
    pub port: u16,
    pub tunnel_addr: Option<String>,
}

impl Default for HttpConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            ip: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            port: DEFAULT_HTTP_PORT,
            tunnel_addr: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TunnelConfig {
    pub enabled: bool,
    pub ip: IpAddr,
    pub port: u16,
}

impl Default for TunnelConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            ip: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            port: DEFAULT_TUNNEL_PORT,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LimitsConfig {
    pub handshake_timeout: Duration,
    pub connect_timeout: Duration,
    pub response_timeout: Duration,
    pub max_connections: usize,
}

impl Default for LimitsConfig {
    fn default() -> Self {
        Self {
            handshake_timeout: Duration::from_secs(DEFAULT_HANDSHAKE_TIMEOUT_SECS),
            connect_timeout: Duration::from_secs(DEFAULT_CONNECT_TIMEOUT_SECS),
            response_timeout: Duration::from_secs(DEFAULT_RESPONSE_TIMEOUT_SECS),
            max_connections: DEFAULT_MAX_CONNECTIONS,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileConfig {
    socks5: Option<FileSocks5>,
    http: Option<FileHttp>,
    tunnel: Option<FileTunnel>,
    proxy: Option<FileProxy>,
    limits: Option<FileLimits>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileProxy {
    socks5: Option<FileSocks5>,
    http: Option<FileHttp>,
    tunnel: Option<FileTunnel>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileSocks5 {
    enabled: Option<bool>,
    ip: Option<IpAddr>,
    port: Option<u16>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileHttp {
    enabled: Option<bool>,
    ip: Option<IpAddr>,
    port: Option<u16>,
    tunnel_addr: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileTunnel {
    enabled: Option<bool>,
    ip: Option<IpAddr>,
    port: Option<u16>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileLimits {
    handshake_timeout: Option<u64>,
    connect_timeout: Option<u64>,
    response_timeout: Option<u64>,
    max_connections: Option<usize>,
}

fn load_file_config(path: &Path) -> anyhow::Result<FileConfig> {
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("read config file {}", path.display()))?;
    let config: FileConfig = toml::from_str(&content)
        .with_context(|| format!("parse TOML config file {}", path.display()))?;
    debug!("loaded config file {}", path.display());
    Ok(config)
}

fn merge_section<T>(
    name: &str,
    top_level: Option<T>,
    nested: Option<T>,
) -> anyhow::Result<Option<T>> {
    if top_level.is_some() && nested.is_some() {
        bail!("config file defines both [{name}] and [proxy.{name}]");
    }
    Ok(top_level.or(nested))
}

impl Cli {
    pub fn into_config(self) -> anyhow::Result<AppConfig> {
        let file = match &self.config {
            Some(path) => load_file_config(path)?,
            None => FileConfig::default(),
        };
        self.resolve(file)
    }

    fn resolve(self, file: FileConfig) -> anyhow::Result<AppConfig> {
        let FileConfig {
            socks5: top_socks5,
            http: top_http,
            tunnel: top_tunnel,
            proxy,
            limits: file_limits,
        } = file;

        let (file_socks5, file_http, file_tunnel) = match proxy {
            Some(proxy) => (
                merge_section("socks5", top_socks5, proxy.socks5)?,
                merge_section("http", top_http, proxy.http)?,
                merge_section("tunnel", top_tunnel, proxy.tunnel)?,
            ),
            None => (top_socks5, top_http, top_tunnel),
        };

        let socks5_default = Socks5Config::default();
        let socks5 = Socks5Config {
            enabled: self.proxy.socks5.enabled
                || file_socks5
                    .as_ref()
                    .and_then(|config| config.enabled)
                    .unwrap_or(false),
            ip: self
                .proxy
                .socks5
                .ip
                .or_else(|| file_socks5.as_ref().and_then(|config| config.ip))
                .unwrap_or(socks5_default.ip),
            port: self
                .proxy
                .socks5
                .port
                .or_else(|| file_socks5.as_ref().and_then(|config| config.port))
                .unwrap_or(socks5_default.port),
        };

        let http_default = HttpConfig::default();
        let http = HttpConfig {
            enabled: self.proxy.http.enabled
                || file_http
                    .as_ref()
                    .and_then(|config| config.enabled)
                    .unwrap_or(false),
            ip: self
                .proxy
                .http
                .ip
                .or_else(|| file_http.as_ref().and_then(|config| config.ip))
                .unwrap_or(http_default.ip),
            port: self
                .proxy
                .http
                .port
                .or_else(|| file_http.as_ref().and_then(|config| config.port))
                .unwrap_or(http_default.port),
            tunnel_addr: self
                .proxy
                .http
                .tunnel_addr
                .or_else(|| {
                    file_http
                        .as_ref()
                        .and_then(|config| config.tunnel_addr.clone())
                })
                .or(http_default.tunnel_addr),
        };
        if http
            .tunnel_addr
            .as_deref()
            .is_some_and(|addr| addr.trim().is_empty())
        {
            bail!("http tunnel_addr must not be empty");
        }

        let tunnel_default = TunnelConfig::default();
        let tunnel = TunnelConfig {
            enabled: self.proxy.tunnel.enabled
                || file_tunnel
                    .as_ref()
                    .and_then(|config| config.enabled)
                    .unwrap_or(false),
            ip: self
                .proxy
                .tunnel
                .ip
                .or_else(|| file_tunnel.as_ref().and_then(|config| config.ip))
                .unwrap_or(tunnel_default.ip),
            port: self
                .proxy
                .tunnel
                .port
                .or_else(|| file_tunnel.as_ref().and_then(|config| config.port))
                .unwrap_or(tunnel_default.port),
        };

        let file_limits = file_limits.unwrap_or_default();

        let handshake_timeout_secs = self
            .limits
            .handshake_timeout
            .or(file_limits.handshake_timeout)
            .unwrap_or(DEFAULT_HANDSHAKE_TIMEOUT_SECS);
        let connect_timeout_secs = self
            .limits
            .connect_timeout
            .or(file_limits.connect_timeout)
            .unwrap_or(DEFAULT_CONNECT_TIMEOUT_SECS);
        let response_timeout_secs = self
            .limits
            .response_timeout
            .or(file_limits.response_timeout)
            .unwrap_or(DEFAULT_RESPONSE_TIMEOUT_SECS);
        let max_connections = self
            .limits
            .max_connections
            .or(file_limits.max_connections)
            .unwrap_or(DEFAULT_MAX_CONNECTIONS);

        if handshake_timeout_secs == 0 {
            bail!("handshake_timeout must be greater than 0 seconds");
        }
        if connect_timeout_secs == 0 {
            bail!("connect_timeout must be greater than 0 seconds");
        }
        if response_timeout_secs == 0 {
            bail!("response_timeout must be greater than 0 seconds");
        }
        if max_connections == 0 {
            bail!("max_connections must be greater than 0");
        }

        let limits = LimitsConfig {
            handshake_timeout: Duration::from_secs(handshake_timeout_secs),
            connect_timeout: Duration::from_secs(connect_timeout_secs),
            response_timeout: Duration::from_secs(response_timeout_secs),
            max_connections,
        };

        if !socks5.enabled && !http.enabled && !tunnel.enabled {
            bail!(
                "at least one proxy service must be enabled via --socks5/--http/--tunnel or the config file"
            );
        }

        Ok(AppConfig {
            socks5,
            http,
            tunnel,
            limits,
        })
    }
}

pub fn parse() -> anyhow::Result<AppConfig> {
    let cli = Cli::parse();
    debug!("{cli:#?}");
    cli.into_config()
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    fn cli(args: &[&str]) -> Cli {
        Cli::try_parse_from(args.iter().copied()).unwrap()
    }

    #[test]
    fn parses_listen_ip_addresses() {
        let args = cli(&[
            "bubble",
            "--socks5",
            "--socks5-ip=::1",
            "--socks5-port=11080",
        ]);
        assert!(args.proxy.socks5.enabled);
        assert_eq!(args.proxy.socks5.ip, Some("::1".parse::<IpAddr>().unwrap()));
        assert_eq!(args.proxy.socks5.port, Some(11080));

        let config = cli(&["bubble", "--http"]).into_config().unwrap();
        assert!(config.http.enabled);
        assert_eq!(config.http.ip, "0.0.0.0".parse::<IpAddr>().unwrap());
        assert_eq!(config.http.port, 1081);
        assert!(!config.socks5.enabled);
        assert!(!config.tunnel.enabled);

        let config = cli(&["bubble", "--tunnel"]).into_config().unwrap();
        assert!(config.tunnel.enabled);
        assert_eq!(config.tunnel.ip, "0.0.0.0".parse::<IpAddr>().unwrap());
        assert_eq!(config.tunnel.port, 1082);
    }

    #[test]
    fn rejects_invalid_listen_ip_address() {
        assert!(Cli::try_parse_from(["bubble", "--socks5", "--socks5-ip=not-an-ip"]).is_err());
        assert!(Cli::try_parse_from(["bubble", "--http", "--http-ip=not-an-ip"]).is_err());
        assert!(Cli::try_parse_from(["bubble", "--tunnel", "--tunnel-ip=not-an-ip"]).is_err());
    }

    #[test]
    fn parses_default_and_custom_limits() {
        let config = cli(&["bubble", "--socks5"]).into_config().unwrap();
        assert_eq!(config.limits, LimitsConfig::default());
        assert_eq!(config.limits.handshake_timeout, Duration::from_secs(10));
        assert_eq!(config.limits.connect_timeout, Duration::from_secs(10));
        assert_eq!(config.limits.response_timeout, Duration::from_secs(30));
        assert_eq!(config.limits.max_connections, 1024);

        let config = cli(&[
            "bubble",
            "--socks5",
            "--handshake-timeout=2",
            "--connect-timeout=3",
            "--response-timeout=4",
            "--max-connections=5",
        ])
        .into_config()
        .unwrap();
        assert_eq!(config.limits.handshake_timeout, Duration::from_secs(2));
        assert_eq!(config.limits.connect_timeout, Duration::from_secs(3));
        assert_eq!(config.limits.response_timeout, Duration::from_secs(4));
        assert_eq!(config.limits.max_connections, 5);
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

    #[test]
    fn loads_services_and_limits_from_toml() {
        let toml = r#"
            [socks5]
            enabled = true
            ip = "127.0.0.1"
            port = 11080

            [http]
            enabled = true
            ip = "::1"
            tunnel_addr = "127.0.0.1:11082"

            [limits]
            handshake_timeout = 2
            connect_timeout = 3
            response_timeout = 4
            max_connections = 8
        "#;
        let file: FileConfig = toml::from_str(toml).unwrap();
        let config = cli(&["bubble", "--config=unused.toml"])
            .resolve(file)
            .unwrap();

        assert_eq!(
            config.socks5,
            Socks5Config {
                enabled: true,
                ip: "127.0.0.1".parse().unwrap(),
                port: 11080,
            }
        );
        assert_eq!(
            config.http,
            HttpConfig {
                enabled: true,
                ip: "::1".parse().unwrap(),
                port: 1081,
                tunnel_addr: Some("127.0.0.1:11082".to_string()),
            }
        );
        assert_eq!(config.tunnel, TunnelConfig::default());
        assert_eq!(
            config.limits,
            LimitsConfig {
                handshake_timeout: Duration::from_secs(2),
                connect_timeout: Duration::from_secs(3),
                response_timeout: Duration::from_secs(4),
                max_connections: 8,
            }
        );
    }

    #[test]
    fn cli_options_override_toml() {
        let toml = r#"
            [socks5]
            enabled = true
            ip = "0.0.0.0"
            port = 1080

            [tunnel]
            enabled = true
            port = 2082

            [limits]
            handshake_timeout = 5
            max_connections = 4
        "#;
        let file: FileConfig = toml::from_str(toml).unwrap();
        let config = cli(&[
            "bubble",
            "--config=unused.toml",
            "--socks5-ip=127.0.0.1",
            "--socks5-port=2080",
            "--handshake-timeout=1",
            "--max-connections=16",
        ])
        .resolve(file)
        .unwrap();

        assert!(config.socks5.enabled);
        assert_eq!(config.socks5.ip, "127.0.0.1".parse::<IpAddr>().unwrap());
        assert_eq!(config.socks5.port, 2080);
        assert!(!config.http.enabled);
        assert!(config.tunnel.enabled);
        assert_eq!(config.tunnel.port, 2082);
        assert_eq!(config.limits.handshake_timeout, Duration::from_secs(1));
        assert_eq!(config.limits.connect_timeout, Duration::from_secs(10));
        assert_eq!(config.limits.response_timeout, Duration::from_secs(30));
        assert_eq!(config.limits.max_connections, 16);
    }

    #[test]
    fn supports_nested_proxy_sections() {
        let toml = r#"
            [proxy.http]
            enabled = true
            ip = "127.0.0.1"
            port = 3081
            tunnel_addr = "127.0.0.1:3082"

            [proxy.tunnel]
            enabled = true
            port = 3082
        "#;
        let file: FileConfig = toml::from_str(toml).unwrap();
        let config = cli(&["bubble", "--config=unused.toml"])
            .resolve(file)
            .unwrap();

        assert!(!config.socks5.enabled);
        assert!(config.http.enabled);
        assert_eq!(config.http.ip, "127.0.0.1".parse::<IpAddr>().unwrap());
        assert_eq!(config.http.port, 3081);
        assert_eq!(config.http.tunnel_addr, Some("127.0.0.1:3082".to_string()));
        assert!(config.tunnel.enabled);
        assert_eq!(config.tunnel.port, 3082);
    }

    #[test]
    fn rejects_conflicting_and_unknown_config_fields() {
        let both = r#"
            [socks5]
            enabled = true
            [proxy.socks5]
            enabled = false
        "#;
        let file: FileConfig = toml::from_str(both).unwrap();
        assert!(
            cli(&["bubble", "--config=unused.toml"])
                .resolve(file)
                .is_err()
        );

        let unknown = r#"
            [socks5]
            enabled = true
            typo_field = 1
        "#;
        assert!(toml::from_str::<FileConfig>(unknown).is_err());

        let invalid_ip = r#"
            [socks5]
            enabled = true
            ip = "not-an-ip"
        "#;
        assert!(toml::from_str::<FileConfig>(invalid_ip).is_err());
    }

    #[test]
    fn rejects_config_without_enabled_service_or_with_zero_limits() {
        let empty: FileConfig = toml::from_str("").unwrap();
        assert!(
            cli(&["bubble", "--config=unused.toml"])
                .resolve(empty)
                .is_err()
        );

        let zero_timeout: FileConfig = toml::from_str(
            r#"
            [socks5]
            enabled = true
            [limits]
            handshake_timeout = 0
        "#,
        )
        .unwrap();
        assert!(
            cli(&["bubble", "--config=unused.toml"])
                .resolve(zero_timeout)
                .is_err()
        );

        let zero_max: FileConfig = toml::from_str(
            r#"
            [socks5]
            enabled = true
            [limits]
            max_connections = 0
        "#,
        )
        .unwrap();
        assert!(
            cli(&["bubble", "--config=unused.toml"])
                .resolve(zero_max)
                .is_err()
        );
    }

    #[test]
    fn loads_toml_config_from_disk() {
        let path =
            std::env::temp_dir().join(format!("bubble-config-test-{}.toml", std::process::id()));
        std::fs::write(
            &path,
            r#"
            [http]
            enabled = true
            ip = "127.0.0.1"
            port = 41081

            [limits]
            response_timeout = 7
        "#,
        )
        .unwrap();
        let config = cli(&["bubble", "--config", path.to_str().unwrap()])
            .into_config()
            .unwrap();
        std::fs::remove_file(&path).ok();

        assert!(config.http.enabled);
        assert_eq!(config.http.ip, "127.0.0.1".parse::<IpAddr>().unwrap());
        assert_eq!(config.http.port, 41081);
        assert_eq!(config.limits.response_timeout, Duration::from_secs(7));
    }
}
