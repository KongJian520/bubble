use std::net::SocketAddr;
use std::process::ExitCode;

use anyhow::Context;
use tokio::signal;
use tokio::task::JoinSet;
use tracing::error;

mod cli;
mod init;
mod proxy;

#[tokio::main]
async fn main() -> ExitCode {
    init::init();

    let config = match cli::parse() {
        Ok(config) => config,
        Err(err) => {
            error!("{err:?}");
            return ExitCode::FAILURE;
        }
    };

    match run(config).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            error!("{err:?}");
            ExitCode::FAILURE
        }
    }
}

async fn run(config: cli::AppConfig) -> anyhow::Result<()> {
    let mut services = JoinSet::new();
    let limits = proxy::Config {
        handshake_timeout: config.limits.handshake_timeout,
        connect_timeout: config.limits.connect_timeout,
        response_timeout: config.limits.response_timeout,
        max_connections: config.limits.max_connections,
    };

    if config.socks5.enabled {
        let addr = SocketAddr::new(config.socks5.ip, config.socks5.port);
        services.spawn(proxy::socks5::start(addr, limits));
    }

    if config.http.enabled {
        let addr = SocketAddr::new(config.http.ip, config.http.port);
        let tunnel_addr = config.http.tunnel_addr.clone();
        services.spawn(proxy::http::start(addr, tunnel_addr, limits));
    }

    if config.tunnel.enabled {
        let addr = SocketAddr::new(config.tunnel.ip, config.tunnel.port);
        services.spawn(proxy::tunnel::start(addr, limits));
    }

    tokio::select! {
        result = services.join_next() => match result {
            Some(Ok(Ok(()))) => anyhow::bail!("proxy service stopped unexpectedly"),
            Some(Ok(Err(err))) => Err(err),
            Some(Err(join_err)) => Err(join_err).context("proxy service task failed"),
            None => anyhow::bail!("no proxy service is running"),
        },
        result = signal::ctrl_c() => {
            result.context("wait for Ctrl-C")?;
            Ok(())
        }
    }
}
