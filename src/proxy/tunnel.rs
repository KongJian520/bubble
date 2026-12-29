use std::{net::SocketAddr, sync::Arc, time::Duration};

use anyhow::Context;

use tokio::io::{self, AsyncReadExt};
use tokio::sync::Semaphore;
use tokio::{
    net::{TcpListener, TcpStream},
    time,
};
use tracing::{error, instrument, warn};

use super::Config;

pub async fn start(addr: SocketAddr, config: Config) -> anyhow::Result<()> {
    let l = TcpListener::bind(addr)
        .await
        .with_context(|| format!("bind tunnel server on {addr}"))?;
    tracing::info!("tunnel server listening on {addr}");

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
                            "tunnel connection limit ({}) reached, rejecting {}",
                            config.max_connections, peer_addr
                        );
                        drop(s);
                        continue;
                    }
                };
                tokio::spawn(async move {
                    let _permit = permit;
                    if let Err(e) = handle_socket(s, config).await {
                        warn!(%peer_addr, "tunnel connection failed: {e:?}");
                    }
                });
            }
        }
    }
}

#[instrument(skip(s), fields(
    peer_addr = ?s.peer_addr().ok(),
    local_addr = ?s.local_addr().ok()
))]
async fn handle_socket(mut s: TcpStream, config: Config) -> anyhow::Result<()> {
    let len = tokio::time::timeout(config.handshake_timeout, s.read_u16())
        .await
        .context("tunnel: read length timed out")?
        .context("s.read_u16")? as usize;
    let mut addr = vec![0; len];

    tokio::time::timeout(config.handshake_timeout, s.read_exact(&mut addr))
        .await
        .context("tunnel: read address timed out")?
        .context("s.read_exact")?;
    let addr = std::str::from_utf8(&addr).context("from_utf8")?;

    let mut server = tokio::time::timeout(config.connect_timeout, TcpStream::connect(addr))
        .await
        .context("tunnel: connect timed out")?
        .with_context(|| format!("connect to {addr}"))?;
    io::copy_bidirectional(&mut s, &mut server)
        .await
        .context("io::copy_bidirectional")?;

    Ok(())
}
