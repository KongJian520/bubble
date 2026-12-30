use std::{net::SocketAddr, sync::Arc, time::Duration};

use anyhow::Context;
use tokio::{
    net::{TcpListener, TcpSocket},
    sync::Semaphore,
    time,
};
use tracing::{error, warn};

use super::Config;
use crate::auth::Authenticator;

mod connection;
mod util;

// https://www.rfc-editor.org/rfc/rfc1928
// https://www.rfc-editor.org/rfc/rfc1929

pub async fn start(
    addr: SocketAddr,
    config: Config,
    authenticator: Option<Arc<Authenticator>>,
) -> anyhow::Result<()> {
    let socket = if addr.is_ipv4() {
        TcpSocket::new_v4().context("create IPv4 socket")
    } else {
        TcpSocket::new_v6().context("create IPv6 socket")
    }?;

    #[cfg(unix)]
    {
        socket
            .set_reuseaddr(true)
            .context("set SO_REUSEADDR on SOCKS5 listener")?;
        socket
            .set_reuseport(true)
            .context("set SO_REUSEPORT on SOCKS5 listener")?;
    }

    socket
        .bind(addr)
        .with_context(|| format!("bind SOCKS5 proxy on {addr}"))?;
    let listener: TcpListener = socket
        .listen(1024)
        .with_context(|| format!("listen on {addr} for SOCKS5 proxy"))?;
    tracing::info!("SOCKS5 proxy listening on {addr}");

    let semaphore = Arc::new(Semaphore::new(config.max_connections));

    loop {
        match listener.accept().await {
            Err(e) => {
                error!("listener.accept: {:?}", e);
                time::sleep(Duration::from_secs(1)).await;
            }
            Ok((socket, peer_addr)) => {
                let permit = match semaphore.clone().try_acquire_owned() {
                    Ok(permit) => permit,
                    Err(_) => {
                        warn!(
                            "SOCKS5 connection limit ({}) reached, rejecting {}",
                            config.max_connections, peer_addr
                        );
                        drop(socket);
                        continue;
                    }
                };
                let authenticator = authenticator.clone();
                tokio::spawn(async move {
                    let _permit = permit;
                    connection::process(socket, config, authenticator).await;
                });
            }
        }
    }
}
