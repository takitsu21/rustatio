//! In-memory stand-ins for the network, so tests open no socket.

use crate::protocol::tracker::{HttpClient, HttpResponse, HttpResult};
use crate::proxy::TrackerHttpClient;
use reqwest::StatusCode;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

/// A valid announce reply with 5 seeders and 3 leechers.
pub const ANNOUNCE: &str = "d8:completei5e10:incompletei3e8:intervali1800ee";

type Reply = dyn Fn(String) -> Pin<Box<dyn Future<Output = HttpResult> + Send>> + Send + Sync;

#[derive(Clone)]
pub(crate) struct FakeTracker(Arc<Reply>);

impl std::fmt::Debug for FakeTracker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FakeTracker")
    }
}

#[cfg_attr(not(target_arch = "wasm32"), async_trait::async_trait)]
#[cfg_attr(target_arch = "wasm32", async_trait::async_trait(?Send))]
impl HttpClient for FakeTracker {
    async fn get(&self, url: String, _agent: String) -> HttpResult {
        (self.0)(url).await
    }
}

/// Client whose tracker requests are answered by `reply`, which receives the requested URL.
pub fn fake_tracker<F, Fut>(reply: F) -> TrackerHttpClient
where
    F: Fn(String) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = HttpResult> + Send + 'static,
{
    TrackerHttpClient::fake(FakeTracker(Arc::new(move |url| Box::pin(reply(url)))))
}

/// Client whose tracker requests all get the same successful reply.
pub fn fixed_tracker(body: impl Into<String>) -> TrackerHttpClient {
    let body = body.into();
    fake_tracker(move |_| std::future::ready(ok(&body)))
}

pub fn ok(body: &str) -> HttpResult {
    Ok(HttpResponse::new(StatusCode::OK, body.into()))
}

#[cfg(not(target_arch = "wasm32"))]
pub use network::FakeNetwork;

#[cfg(not(target_arch = "wasm32"))]
mod network {
    use crate::peer_listener::{PeerNetwork, PeerSocket, PeerStream};
    use async_trait::async_trait;
    use std::collections::HashMap;
    use std::io::{Error, ErrorKind, Result};
    use std::net::{Ipv4Addr, SocketAddr};
    use std::sync::{Mutex, PoisonError};
    use tokio::io::DuplexStream;
    use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

    /// Ports that only exist in memory. A port is free again once its socket is dropped.
    #[derive(Default)]
    pub struct FakeNetwork(Mutex<HashMap<u16, UnboundedSender<DuplexStream>>>);

    impl FakeNetwork {
        /// Connect to the socket bound on `port`.
        pub fn connect(&self, port: u16) -> Result<DuplexStream> {
            let (near, far) = tokio::io::duplex(1024);
            let ports = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let socket = ports.get(&port).ok_or(ErrorKind::ConnectionRefused)?;
            socket.send(far).map_err(|_| ErrorKind::ConnectionRefused)?;
            Ok(near)
        }
    }

    #[async_trait]
    impl PeerNetwork for FakeNetwork {
        async fn bind(&self, port: u16) -> Result<Box<dyn PeerSocket>> {
            let mut ports = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            if ports.get(&port).is_some_and(|socket| !socket.is_closed()) {
                return Err(ErrorKind::AddrInUse.into());
            }
            let (sender, receiver) = unbounded_channel();
            ports.insert(port, sender);
            Ok(Box::new(FakeSocket(receiver)))
        }
    }

    struct FakeSocket(UnboundedReceiver<DuplexStream>);

    #[async_trait]
    impl PeerSocket for FakeSocket {
        async fn accept(&mut self) -> Result<(Box<dyn PeerStream>, SocketAddr)> {
            let stream = self.0.recv().await.ok_or_else(|| Error::other("network is gone"))?;
            Ok((Box::new(stream), SocketAddr::from((Ipv4Addr::LOCALHOST, 0))))
        }
    }
}
