//! The WebRTC runtime with large UDP socket buffers.
//!
//! A 1080p60 stream of a busy game peaks at several hundred packets in a
//! burst (a keyframe alone spans over a hundred). Windows gives a UDP socket
//! a small receive buffer by default, so those bursts overflowed it and the
//! packets were lost inside the machine: a third of a game stream in tests,
//! seen as frozen and smeared video. WebRTC binds its sockets itself, but
//! wraps each one through the runtime, which is where the buffers grow.

use std::fmt;
use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use webrtc::runtime::{
    default_runtime, AsyncInterval, AsyncTcpListener, AsyncTcpStream, AsyncUdpSocket, JoinHandle,
    Runtime,
};

/// Receive and send buffer asked for each socket. The system may grant less.
pub const SOCKET_BUFFER: usize = 8 * 1024 * 1024;

/// The default runtime with `SOCKET_BUFFER` on every UDP socket.
pub fn media_runtime() -> Option<Arc<dyn Runtime>> {
    default_runtime().map(|inner| Arc::new(BigBuffers { inner, own: None }) as Arc<dyn Runtime>)
}

/// Like [`media_runtime`], but every task, the peer's driver included, and
/// every socket live on the returned tokio runtime. Shutting that runtime
/// down ends the peer for sure: webrtc otherwise runs drivers on a shared
/// process-wide pool, where one stuck peer stalled every later one.
pub fn owned_media_runtime() -> Option<(Arc<dyn Runtime>, tokio::runtime::Runtime)> {
    let own = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("stream-peer")
        .enable_all()
        .build()
        .ok()?;
    let inner = default_runtime()?;
    let runtime = BigBuffers {
        inner,
        own: Some(own.handle().clone()),
    };
    Some((Arc::new(runtime) as Arc<dyn Runtime>, own))
}

/// Best effort: a refused size keeps the system default, as before.
fn enlarge(socket: &std::net::UdpSocket) {
    let sock = socket2::SockRef::from(socket);
    let _ = sock.set_recv_buffer_size(SOCKET_BUFFER);
    let _ = sock.set_send_buffer_size(SOCKET_BUFFER);
}

struct BigBuffers {
    inner: Arc<dyn Runtime>,
    /// The peer's own runtime, when it has one.
    own: Option<tokio::runtime::Handle>,
}

impl BigBuffers {
    /// Runs `f` inside the peer's own runtime, so what it creates lives there.
    fn within<T>(&self, f: impl FnOnce() -> T) -> T {
        let _guard = self.own.as_ref().map(|handle| handle.enter());
        f()
    }
}

impl fmt::Debug for BigBuffers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BigBuffers")
    }
}

impl Runtime for BigBuffers {
    fn spawn(&self, future: Pin<Box<dyn Future<Output = ()> + Send>>) -> Box<dyn JoinHandle> {
        self.within(|| self.inner.spawn(future))
    }

    fn spawn_reactor(
        &self,
        reactor_pool_size: usize,
        future: Pin<Box<dyn Future<Output = ()> + Send>>,
    ) -> Box<dyn JoinHandle> {
        match &self.own {
            // A plain task on the peer's runtime instead of the shared pool.
            Some(_) => self.spawn(future),
            None => self.inner.spawn_reactor(reactor_pool_size, future),
        }
    }

    fn wrap_udp_socket(&self, socket: std::net::UdpSocket) -> io::Result<Arc<dyn AsyncUdpSocket>> {
        enlarge(&socket);
        self.within(|| self.inner.wrap_udp_socket(socket))
    }

    fn wrap_tcp_listener(
        &self,
        listener: std::net::TcpListener,
    ) -> io::Result<Arc<dyn AsyncTcpListener>> {
        self.within(|| self.inner.wrap_tcp_listener(listener))
    }

    fn connect_tcp<'a>(
        &'a self,
        remote_addr: SocketAddr,
    ) -> Pin<Box<dyn Future<Output = io::Result<Arc<dyn AsyncTcpStream>>> + Send + 'a>> {
        self.inner.connect_tcp(remote_addr)
    }

    fn resolve_host<'a>(
        &'a self,
        host: &'a str,
    ) -> Pin<Box<dyn Future<Output = io::Result<Vec<SocketAddr>>> + Send + 'a>> {
        self.inner.resolve_host(host)
    }

    fn now(&self) -> std::time::Instant {
        self.inner.now()
    }

    fn sleep(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        self.within(|| self.inner.sleep(duration))
    }

    fn interval(&self, period: Duration) -> Box<dyn AsyncInterval> {
        self.within(|| self.inner.interval(period))
    }

    fn block_on(&self, future: Pin<Box<dyn Future<Output = ()> + '_>>) {
        self.inner.block_on(future)
    }

    fn yield_now(&self) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        self.inner.yield_now()
    }

    fn name(&self) -> &'static str {
        self.inner.name()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sockets_get_large_buffers() {
        let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        enlarge(&socket);
        let sock = socket2::SockRef::from(&socket);
        assert_eq!(sock.recv_buffer_size().unwrap(), SOCKET_BUFFER);
        assert_eq!(sock.send_buffer_size().unwrap(), SOCKET_BUFFER);
    }
}
