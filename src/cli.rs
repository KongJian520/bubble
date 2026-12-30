use std::{
    collections::HashMap,
    fmt,
    marker::PhantomData,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::Path,
    time::Duration,
};

use anyhow::{Context, bail};
use clap::Parser;
use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer};
use tracing::debug;

mod help;

pub const DEFAULT_SOCKS5_PORT: u16 = 1080;
pub const DEFAULT_HTTP_PORT: u16 = 1081;
pub const DEFAULT_TUNNEL_PORT: u16 = 1082;
pub const DEFAULT_HANDSHAKE_TIMEOUT_SECS: u64 = 10;
pub const DEFAULT_CONNECT_TIMEOUT_SECS: u64 = 10;
pub const DEFAULT_RESPONSE_TIMEOUT_SECS: u64 = 30;
pub const DEFAULT_MAX_CONNECTIONS: usize = 1024;
pub const DEFAULT_IDLE_TIMEOUT_SECS: u64 = 300;
pub const MAX_TIMEOUT_SECS: u64 = 365 * 24 * 60 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuthMode {
    Enable,
    Disable,
}

impl AuthMode {
    fn is_enable(self) -> bool {
        matches!(self, AuthMode::Enable)
    }
}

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

    /// Idle timeout in seconds for established proxy connections (0 disables) [default: 300]
    #[arg(long, value_name = "SECONDS", value_parser = parse_u64)]
    pub idle_timeout: Option<u64>,
}

fn parse_positive_u64(value: &str) -> Result<u64, String> {
    let number: u64 = value
        .parse()
        .map_err(|_| format!("invalid number of seconds: {value}"))?;
    if number == 0 {
        return Err("timeout must be greater than 0 seconds".to_string());
    }
    if number > MAX_TIMEOUT_SECS {
        return Err(format!(
            "timeout must not exceed {MAX_TIMEOUT_SECS} seconds"
        ));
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
    if number > tokio::sync::Semaphore::MAX_PERMITS {
        return Err("max connections is too large".to_string());
    }
    Ok(number)
}

fn parse_u64(value: &str) -> Result<u64, String> {
    let number: u64 = value
        .parse()
        .map_err(|_| format!("invalid number of seconds: {value}"))?;
    if number > MAX_TIMEOUT_SECS {
        return Err(format!(
            "timeout must not exceed {MAX_TIMEOUT_SECS} seconds"
        ));
    }
    Ok(number)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppConfig {
    pub socks5: Vec<Socks5Config>,
    pub http: Vec<HttpConfig>,
    pub tunnel: Vec<TunnelConfig>,
    pub limits: LimitsConfig,
}

pub type InlineUsers = Vec<(String, String)>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Socks5Config {
    pub ip: IpAddr,
    pub port: u16,
    pub users: Option<InlineUsers>,
}

impl Default for Socks5Config {
    fn default() -> Self {
        Self {
            ip: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            port: DEFAULT_SOCKS5_PORT,
            users: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpConfig {
    pub ip: IpAddr,
    pub port: u16,
    pub tunnel_addr: Option<String>,
    pub users: Option<InlineUsers>,
}

impl Default for HttpConfig {
    fn default() -> Self {
        Self {
            ip: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            port: DEFAULT_HTTP_PORT,
            tunnel_addr: None,
            users: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TunnelConfig {
    pub ip: IpAddr,
    pub port: u16,
}

impl Default for TunnelConfig {
    fn default() -> Self {
        Self {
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
    pub idle_timeout: Option<Duration>,
}

impl Default for LimitsConfig {
    fn default() -> Self {
        Self {
            handshake_timeout: Duration::from_secs(DEFAULT_HANDSHAKE_TIMEOUT_SECS),
            connect_timeout: Duration::from_secs(DEFAULT_CONNECT_TIMEOUT_SECS),
            response_timeout: Duration::from_secs(DEFAULT_RESPONSE_TIMEOUT_SECS),
            max_connections: DEFAULT_MAX_CONNECTIONS,
            idle_timeout: Some(Duration::from_secs(DEFAULT_IDLE_TIMEOUT_SECS)),
        }
    }
}

type FileUsers = std::collections::BTreeMap<String, String>;

#[derive(Debug)]
enum OneOrMany<T> {
    One(T),
    Many(Vec<T>),
}

impl<'de, T> Deserialize<'de> for OneOrMany<T>
where
    T: Deserialize<'de>,
{
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct OneOrManyVisitor<T>(PhantomData<T>);

        impl<'de, T> Visitor<'de> for OneOrManyVisitor<T>
        where
            T: Deserialize<'de>,
        {
            type Value = OneOrMany<T>;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a table or an array of tables")
            }

            fn visit_seq<A>(self, seq: A) -> Result<Self::Value, A::Error>
            where
                A: de::SeqAccess<'de>,
            {
                let values = Vec::<T>::deserialize(de::value::SeqAccessDeserializer::new(seq))?;
                Ok(OneOrMany::Many(values))
            }

            fn visit_map<A>(self, map: A) -> Result<Self::Value, A::Error>
            where
                A: de::MapAccess<'de>,
            {
                let value = T::deserialize(de::value::MapAccessDeserializer::new(map))?;
                Ok(OneOrMany::One(value))
            }
        }

        deserializer.deserialize_any(OneOrManyVisitor(PhantomData))
    }
}

impl<T> OneOrMany<T> {
    fn into_vec(self) -> Vec<T> {
        match self {
            OneOrMany::One(value) => vec![value],
            OneOrMany::Many(values) => values,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileConfig {
    socks5: Option<OneOrMany<FileSocks5>>,
    http: Option<OneOrMany<FileHttp>>,
    tunnel: Option<OneOrMany<FileTunnel>>,
    proxy: Option<FileProxy>,
    limits: Option<FileLimits>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileProxy {
    socks5: Option<OneOrMany<FileSocks5>>,
    http: Option<OneOrMany<FileHttp>>,
    tunnel: Option<OneOrMany<FileTunnel>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileSocks5 {
    enabled: Option<bool>,
    ip: Option<IpAddr>,
    port: Option<u16>,
    auth: Option<AuthMode>,
    users: Option<FileUsers>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileHttp {
    enabled: Option<bool>,
    ip: Option<IpAddr>,
    port: Option<u16>,
    tunnel_addr: Option<String>,
    auth: Option<AuthMode>,
    users: Option<FileUsers>,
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
    idle_timeout: Option<u64>,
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

fn validate_unique_listen_addresses(
    socks5: &[Socks5Config],
    http: &[HttpConfig],
    tunnel: &[TunnelConfig],
) -> anyhow::Result<()> {
    let mut seen: HashMap<SocketAddr, String> = HashMap::new();

    let listeners = socks5
        .iter()
        .enumerate()
        .map(|(index, config)| {
            (
                SocketAddr::new(config.ip, config.port),
                format!("socks5[{index}]"),
            )
        })
        .chain(http.iter().enumerate().map(|(index, config)| {
            (
                SocketAddr::new(config.ip, config.port),
                format!("http[{index}]"),
            )
        }))
        .chain(tunnel.iter().enumerate().map(|(index, config)| {
            (
                SocketAddr::new(config.ip, config.port),
                format!("tunnel[{index}]"),
            )
        }));

    for (addr, label) in listeners {
        if let Some(previous) = seen.insert(addr, label.clone()) {
            bail!("duplicate listen address {addr}: {previous} and {label}");
        }
    }

    Ok(())
}

fn resolve_auth(
    service: &str,
    mode: Option<AuthMode>,
    users: Option<FileUsers>,
) -> anyhow::Result<Option<InlineUsers>> {
    if !mode.map(AuthMode::is_enable).unwrap_or(false) {
        return Ok(None);
    }

    let Some(users) = users else {
        bail!(
            "{service}: authentication is enabled but users were not specified \
             (use users = {{ username = \"password\" }})"
        );
    };
    let pairs: Vec<(String, String)> = users.into_iter().collect();
    // Validate empty/duplicate users before any listener is started.
    crate::auth::Authenticator::from_pairs(pairs.clone())
        .with_context(|| format!("{service}: invalid users"))?;
    Ok(Some(pairs))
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

        let cli_socks5 = self.proxy.socks5;
        let cli_http = self.proxy.http;
        let cli_tunnel = self.proxy.tunnel;
        let cli_limits = self.limits;

        // SOCKS5: a single [socks5] table or multiple [[socks5]] tables.
        let mut socks5_entries = file_socks5.map(OneOrMany::into_vec).unwrap_or_default();
        if cli_socks5.enabled && socks5_entries.is_empty() {
            socks5_entries.push(FileSocks5::default());
        }
        if let Some(first) = socks5_entries.first_mut() {
            if cli_socks5.enabled {
                first.enabled = Some(true);
            }
            if cli_socks5.ip.is_some() {
                first.ip = cli_socks5.ip;
            }
            if cli_socks5.port.is_some() {
                first.port = cli_socks5.port;
            }
        }
        let socks5_default = Socks5Config::default();
        let mut socks5_configs = Vec::new();
        for entry in socks5_entries {
            let FileSocks5 {
                enabled,
                ip,
                port,
                auth,
                users,
            } = entry;
            // Entries present in the config file are enabled by default;
            // set `enabled = false` to disable an entry.
            if !enabled.unwrap_or(true) {
                continue;
            }
            let users = resolve_auth("socks5", auth, users)?;
            socks5_configs.push(Socks5Config {
                ip: ip.unwrap_or(socks5_default.ip),
                port: port.unwrap_or(socks5_default.port),
                users,
            });
        }

        // HTTP: a single [http] table or multiple [[http]] tables.
        let mut http_entries = file_http.map(OneOrMany::into_vec).unwrap_or_default();
        if cli_http.enabled && http_entries.is_empty() {
            http_entries.push(FileHttp::default());
        }
        if let Some(first) = http_entries.first_mut() {
            if cli_http.enabled {
                first.enabled = Some(true);
            }
            if cli_http.ip.is_some() {
                first.ip = cli_http.ip;
            }
            if cli_http.port.is_some() {
                first.port = cli_http.port;
            }
            if cli_http.tunnel_addr.is_some() {
                first.tunnel_addr = cli_http.tunnel_addr.clone();
            }
        }
        let http_default = HttpConfig::default();
        let mut http_configs = Vec::new();
        for entry in http_entries {
            let FileHttp {
                enabled,
                ip,
                port,
                tunnel_addr,
                auth,
                users,
            } = entry;
            if !enabled.unwrap_or(true) {
                continue;
            }
            if tunnel_addr
                .as_deref()
                .is_some_and(|addr| addr.trim().is_empty())
            {
                bail!("http tunnel_addr must not be empty");
            }
            let users = resolve_auth("http", auth, users)?;
            http_configs.push(HttpConfig {
                ip: ip.unwrap_or(http_default.ip),
                port: port.unwrap_or(http_default.port),
                tunnel_addr: tunnel_addr.or(http_default.tunnel_addr.clone()),
                users,
            });
        }

        // Tunnel: a single [tunnel] table or multiple [[tunnel]] tables.
        // Tunnel is a pure TCP relay and has no authentication setting.
        let mut tunnel_entries = file_tunnel.map(OneOrMany::into_vec).unwrap_or_default();
        if cli_tunnel.enabled && tunnel_entries.is_empty() {
            tunnel_entries.push(FileTunnel::default());
        }
        if let Some(first) = tunnel_entries.first_mut() {
            if cli_tunnel.enabled {
                first.enabled = Some(true);
            }
            if cli_tunnel.ip.is_some() {
                first.ip = cli_tunnel.ip;
            }
            if cli_tunnel.port.is_some() {
                first.port = cli_tunnel.port;
            }
        }
        let tunnel_default = TunnelConfig::default();
        let mut tunnel_configs = Vec::new();
        for entry in tunnel_entries {
            if !entry.enabled.unwrap_or(true) {
                continue;
            }
            tunnel_configs.push(TunnelConfig {
                ip: entry.ip.unwrap_or(tunnel_default.ip),
                port: entry.port.unwrap_or(tunnel_default.port),
            });
        }

        let file_limits = file_limits.unwrap_or_default();

        let handshake_timeout_secs = cli_limits
            .handshake_timeout
            .or(file_limits.handshake_timeout)
            .unwrap_or(DEFAULT_HANDSHAKE_TIMEOUT_SECS);
        let connect_timeout_secs = cli_limits
            .connect_timeout
            .or(file_limits.connect_timeout)
            .unwrap_or(DEFAULT_CONNECT_TIMEOUT_SECS);
        let response_timeout_secs = cli_limits
            .response_timeout
            .or(file_limits.response_timeout)
            .unwrap_or(DEFAULT_RESPONSE_TIMEOUT_SECS);
        let max_connections = cli_limits
            .max_connections
            .or(file_limits.max_connections)
            .unwrap_or(DEFAULT_MAX_CONNECTIONS);
        let idle_timeout_secs = cli_limits
            .idle_timeout
            .or(file_limits.idle_timeout)
            .unwrap_or(DEFAULT_IDLE_TIMEOUT_SECS);

        if handshake_timeout_secs == 0 {
            bail!("handshake_timeout must be greater than 0 seconds");
        }
        if handshake_timeout_secs > MAX_TIMEOUT_SECS {
            bail!("handshake_timeout must not exceed {MAX_TIMEOUT_SECS} seconds");
        }
        if connect_timeout_secs == 0 {
            bail!("connect_timeout must be greater than 0 seconds");
        }
        if connect_timeout_secs > MAX_TIMEOUT_SECS {
            bail!("connect_timeout must not exceed {MAX_TIMEOUT_SECS} seconds");
        }
        if response_timeout_secs == 0 {
            bail!("response_timeout must be greater than 0 seconds");
        }
        if response_timeout_secs > MAX_TIMEOUT_SECS {
            bail!("response_timeout must not exceed {MAX_TIMEOUT_SECS} seconds");
        }
        if idle_timeout_secs > MAX_TIMEOUT_SECS {
            bail!("idle_timeout must not exceed {MAX_TIMEOUT_SECS} seconds");
        }
        if max_connections == 0 {
            bail!("max_connections must be greater than 0");
        }
        if max_connections > tokio::sync::Semaphore::MAX_PERMITS {
            bail!("max_connections is too large");
        }

        let limits = LimitsConfig {
            handshake_timeout: Duration::from_secs(handshake_timeout_secs),
            connect_timeout: Duration::from_secs(connect_timeout_secs),
            response_timeout: Duration::from_secs(response_timeout_secs),
            max_connections,
            idle_timeout: if idle_timeout_secs == 0 {
                None
            } else {
                Some(Duration::from_secs(idle_timeout_secs))
            },
        };

        if socks5_configs.is_empty() && http_configs.is_empty() && tunnel_configs.is_empty() {
            bail!(
                "at least one proxy service must be enabled via --socks5/--http/--tunnel or the config file"
            );
        }

        validate_unique_listen_addresses(&socks5_configs, &http_configs, &tunnel_configs)?;

        Ok(AppConfig {
            socks5: socks5_configs,
            http: http_configs,
            tunnel: tunnel_configs,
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
        assert_eq!(config.http.len(), 1);
        assert_eq!(config.http[0].ip, "0.0.0.0".parse::<IpAddr>().unwrap());
        assert_eq!(config.http[0].port, 1081);
        assert_eq!(config.http[0].users, None);
        assert!(config.socks5.is_empty());
        assert!(config.tunnel.is_empty());

        let config = cli(&["bubble", "--tunnel"]).into_config().unwrap();
        assert_eq!(config.tunnel.len(), 1);
        assert_eq!(config.tunnel[0].ip, "0.0.0.0".parse::<IpAddr>().unwrap());
        assert_eq!(config.tunnel[0].port, 1082);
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
        assert_eq!(config.limits.idle_timeout, Some(Duration::from_secs(300)));

        let config = cli(&[
            "bubble",
            "--socks5",
            "--handshake-timeout=2",
            "--connect-timeout=3",
            "--response-timeout=4",
            "--max-connections=5",
            "--idle-timeout=6",
        ])
        .into_config()
        .unwrap();
        assert_eq!(config.limits.handshake_timeout, Duration::from_secs(2));
        assert_eq!(config.limits.connect_timeout, Duration::from_secs(3));
        assert_eq!(config.limits.response_timeout, Duration::from_secs(4));
        assert_eq!(config.limits.max_connections, 5);
        assert_eq!(config.limits.idle_timeout, Some(Duration::from_secs(6)));

        let config = cli(&["bubble", "--socks5", "--idle-timeout=0"])
            .into_config()
            .unwrap();
        assert_eq!(config.limits.idle_timeout, None);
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
            ["bubble", "--socks5", "--idle-timeout=abc"],
            ["bubble", "--socks5", "--idle-timeout=-1"],
        ] {
            assert!(
                Cli::try_parse_from(args).is_err(),
                "{args:?} should be rejected"
            );
        }

        let too_large_timeout = format!("--handshake-timeout={}", MAX_TIMEOUT_SECS + 1);
        assert!(Cli::try_parse_from(["bubble", "--socks5", too_large_timeout.as_str()]).is_err());
        let too_large_idle = format!("--idle-timeout={}", MAX_TIMEOUT_SECS + 1);
        assert!(Cli::try_parse_from(["bubble", "--socks5", too_large_idle.as_str()]).is_err());
        let too_large_connections = format!(
            "--max-connections={}",
            tokio::sync::Semaphore::MAX_PERMITS + 1
        );
        assert!(
            Cli::try_parse_from(["bubble", "--socks5", too_large_connections.as_str()]).is_err()
        );

        let toml = format!(
            "[socks5]\n[limits]\nhandshake_timeout = {}\n",
            MAX_TIMEOUT_SECS + 1
        );
        let file: FileConfig = toml::from_str(&toml).unwrap();
        assert!(
            cli(&["bubble", "--config=unused.toml"])
                .resolve(file)
                .is_err()
        );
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
            idle_timeout = 9
        "#;
        let file: FileConfig = toml::from_str(toml).unwrap();
        let config = cli(&["bubble", "--config=unused.toml"])
            .resolve(file)
            .unwrap();

        assert_eq!(
            config.socks5,
            vec![Socks5Config {
                ip: "127.0.0.1".parse().unwrap(),
                port: 11080,
                users: None,
            }]
        );
        assert_eq!(
            config.http,
            vec![HttpConfig {
                ip: "::1".parse().unwrap(),
                port: 1081,
                tunnel_addr: Some("127.0.0.1:11082".to_string()),
                users: None,
            }]
        );
        assert!(config.tunnel.is_empty());
        assert_eq!(
            config.limits,
            LimitsConfig {
                handshake_timeout: Duration::from_secs(2),
                connect_timeout: Duration::from_secs(3),
                response_timeout: Duration::from_secs(4),
                max_connections: 8,
                idle_timeout: Some(Duration::from_secs(9)),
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

        assert_eq!(config.socks5.len(), 1);
        assert_eq!(config.socks5[0].ip, "127.0.0.1".parse::<IpAddr>().unwrap());
        assert_eq!(config.socks5[0].port, 2080);
        assert!(config.http.is_empty());
        assert_eq!(config.tunnel.len(), 1);
        assert_eq!(config.tunnel[0].port, 2082);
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

        assert!(config.socks5.is_empty());
        assert_eq!(config.http.len(), 1);
        assert_eq!(config.http[0].ip, "127.0.0.1".parse::<IpAddr>().unwrap());
        assert_eq!(config.http[0].port, 3081);
        assert_eq!(
            config.http[0].tunnel_addr,
            Some("127.0.0.1:3082".to_string())
        );
        assert_eq!(config.tunnel.len(), 1);
        assert_eq!(config.tunnel[0].port, 3082);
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

        assert_eq!(config.http.len(), 1);
        assert_eq!(config.http[0].ip, "127.0.0.1".parse::<IpAddr>().unwrap());
        assert_eq!(config.http[0].port, 41081);
        assert_eq!(config.limits.response_timeout, Duration::from_secs(7));
    }

    #[test]
    fn parses_per_service_auth_from_toml() {
        let toml = r#"
            [[socks5]]
            ip = "127.0.0.1"
            port = 11080
            auth = "enable"
            users = { alice = "secret", bob = "p:ss" }

            [[socks5]]
            ip = "127.0.0.1"
            port = 11081
            auth = "enable"
            users = { carol = "other:pass" }

            [http]
            enabled = true
            auth = "disable"
        "#;
        let file: FileConfig = toml::from_str(toml).unwrap();
        let config = cli(&["bubble", "--config=unused.toml"])
            .resolve(file)
            .unwrap();
        assert_eq!(config.socks5.len(), 2);
        assert_eq!(
            config.socks5[0].users,
            Some(vec![
                ("alice".to_string(), "secret".to_string()),
                ("bob".to_string(), "p:ss".to_string()),
            ])
        );
        assert_eq!(config.socks5[0].port, 11080);
        assert_eq!(
            config.socks5[1].users,
            Some(vec![("carol".to_string(), "other:pass".to_string())])
        );
        assert_eq!(config.socks5[1].port, 11081);
        assert_eq!(config.http.len(), 1);
        assert_eq!(config.http[0].users, None);
    }

    #[test]
    fn rejects_auth_without_users() {
        let toml = r#"
            [socks5]
            enabled = true
            auth = "enable"
        "#;
        let file: FileConfig = toml::from_str(toml).unwrap();
        assert!(
            cli(&["bubble", "--config=unused.toml"])
                .resolve(file)
                .is_err()
        );
    }

    #[test]
    fn rejects_removed_cli_auth_flags() {
        assert!(Cli::try_parse_from(["bubble", "--socks5", "--auth-required"]).is_err());
        assert!(Cli::try_parse_from(["bubble", "--socks5", "--auth-users=users.txt"]).is_err());
    }

    #[test]
    fn parses_multiple_socks5_instances() {
        let toml = r#"
            [[socks5]]
            ip = "127.0.0.1"
            port = 11080
            auth = "enable"
            users = { alice = "secret" }

            [[socks5]]
            ip = "127.0.0.1"
            port = 11081
            auth = "disable"

            [[socks5]]
            ip = "127.0.0.1"
            port = 11082
            auth = "enable"
            users = { carol = "pass" }

            [[socks5]]
            ip = "127.0.0.1"
            port = 11083
            enabled = false
        "#;
        let file: FileConfig = toml::from_str(toml).unwrap();
        let config = cli(&["bubble", "--config=unused.toml"])
            .resolve(file)
            .unwrap();
        assert_eq!(
            config.socks5,
            vec![
                Socks5Config {
                    ip: "127.0.0.1".parse().unwrap(),
                    port: 11080,
                    users: Some(vec![("alice".to_string(), "secret".to_string())]),
                },
                Socks5Config {
                    ip: "127.0.0.1".parse().unwrap(),
                    port: 11081,
                    users: None,
                },
                Socks5Config {
                    ip: "127.0.0.1".parse().unwrap(),
                    port: 11082,
                    users: Some(vec![("carol".to_string(), "pass".to_string())]),
                },
            ]
        );
    }

    #[test]
    fn rejects_invalid_auth_values() {
        assert!(toml::from_str::<FileConfig>("[socks5]\nauth = \"maybe\"\n").is_err());
        assert!(toml::from_str::<FileConfig>("[http]\nauth = \"maybe\"\n").is_err());
        assert!(toml::from_str::<FileConfig>("[socks5]\nauth = true\n").is_err());
        assert!(toml::from_str::<FileConfig>("[http]\nauth = false\n").is_err());
        assert!(toml::from_str::<FileConfig>("[tunnel]\nauth = \"enable\"\n").is_err());
    }

    #[test]
    fn parses_users_table() {
        let toml = r#"
            [[socks5]]
            port = 11080
            auth = "enable"
            users = { alice = "p@ss:w0rd!#$%&*()[]{}", bob = 'C:\path\secret' }

            [[socks5]]
            port = 11081
            auth = "enable"
            users = { dave = "d@ve:pass", "eve@example.com" = "eve secret" }
        "#;
        let file: FileConfig = toml::from_str(toml).unwrap();
        let config = cli(&["bubble", "--config=unused.toml"])
            .resolve(file)
            .unwrap();

        assert_eq!(config.socks5.len(), 2);
        assert_eq!(
            config.socks5[0].users,
            Some(vec![
                ("alice".to_string(), "p@ss:w0rd!#$%&*()[]{}".to_string()),
                ("bob".to_string(), "C:\\path\\secret".to_string()),
            ])
        );
        assert_eq!(
            config.socks5[1].users,
            Some(vec![
                ("dave".to_string(), "d@ve:pass".to_string()),
                ("eve@example.com".to_string(), "eve secret".to_string()),
            ])
        );
    }

    #[test]
    fn rejects_legacy_or_invalid_user_formats() {
        for toml in [
            "[socks5]\nauth = \"enable\"\nusers = [\"alice:secret\"]\n",
            "[socks5]\nauth = \"enable\"\nusers = [[\"alice\", \"secret\"]]\n",
            "[socks5]\nauth = \"enable\"\nusers_file = \"users.txt\"\n",
            "[auth]\nusers_file = \"users.txt\"\n",
        ] {
            assert!(
                toml::from_str::<FileConfig>(toml).is_err(),
                "{toml:?} should be rejected during parsing"
            );
        }

        for toml in [
            "[socks5]\nauth = \"enable\"\nusers = {}\n",
            "[socks5]\nauth = \"enable\"\nusers = { alice = \"\" }\n",
            "[socks5]\nauth = \"enable\"\nusers = { \"a:b\" = \"secret\" }\n",
        ] {
            let file: FileConfig = toml::from_str(toml).unwrap();
            assert!(
                cli(&["bubble", "--config=unused.toml"])
                    .resolve(file)
                    .is_err(),
                "{toml:?} should be rejected during validation"
            );
        }
    }

    #[test]
    fn rejects_duplicate_listen_addresses() {
        let duplicate_socks5 = r#"
            [[socks5]]
            ip = "127.0.0.1"
            port = 11080
            auth = "enable"
            users = { alice = "secret" }

            [[socks5]]
            ip = "127.0.0.1"
            port = 11080
            auth = "enable"
            users = { bob = "secret" }
        "#;
        let file: FileConfig = toml::from_str(duplicate_socks5).unwrap();
        let err = cli(&["bubble", "--config=unused.toml"])
            .resolve(file)
            .unwrap_err();
        assert!(
            err.to_string()
                .contains("duplicate listen address 127.0.0.1:11080: socks5[0] and socks5[1]"),
            "{err}"
        );

        let cross_service = r#"
            [socks5]
            ip = "127.0.0.1"
            port = 11081

            [http]
            ip = "127.0.0.1"
            port = 11081
        "#;
        let file: FileConfig = toml::from_str(cross_service).unwrap();
        let err = cli(&["bubble", "--config=unused.toml"])
            .resolve(file)
            .unwrap_err();
        assert!(
            err.to_string()
                .contains("duplicate listen address 127.0.0.1:11081: socks5[0] and http[0]"),
            "{err}"
        );

        let different_ip_same_port = r#"
            [socks5]
            ip = "127.0.0.1"
            port = 11082

            [http]
            ip = "127.0.0.2"
            port = 11082
        "#;
        let file: FileConfig = toml::from_str(different_ip_same_port).unwrap();
        assert!(
            cli(&["bubble", "--config=unused.toml"])
                .resolve(file)
                .is_ok()
        );
    }
}
