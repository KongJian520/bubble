use std::time::Duration;

#[derive(Debug, Clone, Copy)]
pub struct Config {
    pub handshake_timeout: Duration,
    pub connect_timeout: Duration,
    pub response_timeout: Duration,
    pub max_connections: usize,
}

pub mod http;
pub mod socks5;
pub mod tunnel;
