use std::net::SocketAddr;
use std::process::ExitCode;
use std::sync::Arc;

use anyhow::Context;
use tokio::signal;
use tokio::task::JoinSet;
use tracing::error;

mod auth;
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
        idle_timeout: config.limits.idle_timeout,
    };

    for socks5 in &config.socks5 {
        let addr = SocketAddr::new(socks5.ip, socks5.port);
        let auth = build_authenticator(socks5.users.as_ref())?;
        services.spawn(proxy::socks5::start(addr, limits, auth));
    }

    for http in &config.http {
        let addr = SocketAddr::new(http.ip, http.port);
        let tunnel_addr = http.tunnel_addr.clone();
        let auth = build_authenticator(http.users.as_ref())?;
        services.spawn(proxy::http::start(addr, tunnel_addr, limits, auth));
    }

    for tunnel in &config.tunnel {
        let addr = SocketAddr::new(tunnel.ip, tunnel.port);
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

fn build_authenticator(
    users: Option<&cli::InlineUsers>,
) -> anyhow::Result<Option<Arc<auth::Authenticator>>> {
    match users {
        None => Ok(None),
        Some(pairs) => {
            let authenticator = auth::Authenticator::from_pairs(pairs.clone())?;
            tracing::info!(
                "authentication enabled with {} user(s) from config",
                authenticator.user_count()
            );
            Ok(Some(Arc::new(authenticator)))
        }
    }
}
