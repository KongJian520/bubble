use std::{net::SocketAddr, time::Duration};

use anyhow::Context;

use tokio::io::{self, AsyncReadExt};
use tokio::{
    net::{TcpListener, TcpStream},
    time,
};
use tracing::{error, instrument, warn};

pub async fn start(addr: SocketAddr) -> anyhow::Result<()> {
    let l = TcpListener::bind(addr)
        .await
        .with_context(|| format!("bind tunnel server on {addr}"))?;
    tracing::info!("tunnel server listening on {addr}");

    loop {
        match l.accept().await {
            Err(e) => {
                error!("An error occurred while calling listener.accept: {}", e);
                time::sleep(Duration::from_secs(1)).await;
            }
            Ok((s, peer_addr)) => {
                tokio::spawn(async move {
                    if let Err(e) = handle_socket(s).await {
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
async fn handle_socket(mut s: TcpStream) -> anyhow::Result<()> {
    let len = s.read_u16().await.context("s.read_u16")? as usize;
    let mut addr = vec![0; len];

    s.read_exact(&mut addr).await.context("s.read_exact")?;
    let addr = std::str::from_utf8(&addr).context("from_utf8")?;

    let mut server = TcpStream::connect(addr)
        .await
        .with_context(|| format!("connect to {addr}"))?;
    io::copy_bidirectional(&mut s, &mut server)
        .await
        .context("io::copy_bidirectional")?;

    Ok(())
}
