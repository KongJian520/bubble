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

    let cli = cli::parse();

    match run(cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            error!("{err:?}");
            ExitCode::FAILURE
        }
    }
}

async fn run(cli: cli::Cli) -> anyhow::Result<()> {
    let mut services = JoinSet::new();
    let config = proxy::Config {
        handshake_timeout: cli.limits.handshake_timeout,
        connect_timeout: cli.limits.connect_timeout,
        response_timeout: cli.limits.response_timeout,
        max_connections: cli.limits.max_connections,
    };

    if cli.proxy.socks5.enabled {
        let addr = SocketAddr::new(cli.proxy.socks5.ip, cli.proxy.socks5.port);
        services.spawn(proxy::socks5::start(addr, config));
    }

    if cli.proxy.http.enabled {
        let addr = SocketAddr::new(cli.proxy.http.ip, cli.proxy.http.port);
        let tunnel_addr = cli.proxy.http.tunnel_addr;
        services.spawn(proxy::http::start(addr, tunnel_addr, config));
    }

    if cli.proxy.tunnel.enabled {
        let addr = SocketAddr::new(cli.proxy.tunnel.ip, cli.proxy.tunnel.port);
        services.spawn(proxy::tunnel::start(addr, config));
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
