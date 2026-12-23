//! The tunnel (D:openReplayTunnel): one WebSocket this machine dials out to delurio's edge on 443, over TLS 1.3 with
//! X25519MLKEM768 or not at all (D:tunnel-hybrid-key-exchange), and HTTP/2 on it the other way round: the edge is the
//! client and this machine the server, so nothing here can open anything on delurio's side, and each thing the engine
//! wants is a request `Home` answers or refuses (D:tunnel-calls-out-only). A browser's connection is a CONNECT stream.

use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, ready};
use std::time::Duration;

use bytes::{Buf, Bytes, BytesMut};
use futures_util::{Sink, Stream};
use h2::{RecvStream, SendStream};
use http::{Method, Request, Response, StatusCode};
use rustls::pki_types::ServerName;
use rustls_platform_verifier::BuilderVerifierExt;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;
use tokio::task::JoinSet;
use tokio::time::{Instant, timeout};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::{self, Message};
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::allow::{Address, forbidden};
use crate::home::Home;

/// the WebSocket subprotocol, which the edge and this delurio must both speak
pub const PROTOCOL: &str = "delurio-tunnel.1";
/// the most streams at once (D:openReplayTunnel)
const MAX_STREAMS: u32 = 256;
/// how much may be on its way at once: at 250 ms there and back, a small window would hold every page up
const WINDOW: u32 = 32 * 1024 * 1024;
const STREAM_WINDOW: u32 = 8 * 1024 * 1024;
/// the most a request's body may hold: a flow's result with its pictures
const MAX_BODY: usize = 64 * 1024 * 1024;
const DIAL_TIME: Duration = Duration::from_secs(15);
const APP_TIME: Duration = Duration::from_secs(10);
/// how long the tunnel may stay down before the run is lost (F(cli.replay) `LOST`)
const LOST_AFTER: Duration = Duration::from_secs(60);
const PING_EVERY: Duration = Duration::from_secs(10);
const PING_TIME: Duration = Duration::from_secs(20);

/// Why the tunnel could not be opened.
#[derive(Debug, thiserror::Error)]
pub enum DialError {
    /// the edge answered, and refused the ticket (D:openReplayTunnel.TICKET_INVALID)
    #[error("delurio's edge refused this run's ticket")]
    TicketInvalid,
    /// the edge answered something else
    #[error("delurio's edge answered {0}")]
    Answered(u16),
    /// no TLS 1.3 with X25519MLKEM768
    #[error(
        "no TLS 1.3 connection with the X25519MLKEM768 key exchange to {0}: a proxy on the way that opens TLS and does \
         not know it is the usual reason. delurio does not fall back to a weaker one"
    )]
    KeyExchange(String),
    /// its certificate does not hold
    #[error("the certificate of {0} is not one this machine trusts: {1}")]
    Certificate(String, String),
    /// a proxy on the way refused
    #[error("the proxy {0} answered {1}")]
    Proxy(String, String),
    /// nothing answered
    #[error("{0} did not answer: {1}")]
    Unreachable(String, String),
}

impl DialError {
    /// Whether dialling again could change it.
    fn may_pass(&self) -> bool {
        matches!(self, Self::Unreachable(..) | Self::Answered(500..) | Self::Proxy(..))
    }
}

/// How the tunnel ended, other than by the run's own end.
#[derive(Debug, thiserror::Error)]
pub enum TunnelError {
    /// it was never open
    #[error(transparent)]
    Dial(#[from] DialError),
    /// it stayed down
    #[error("the tunnel stayed down for {after} seconds: {0}", after = LOST_AFTER.as_secs())]
    Lost(DialError),
}

trait Io: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Io for T {}

/// the TLS of the tunnel: TLS 1.3 and X25519MLKEM768 alone, the certificate held to what this machine trusts
fn tls() -> Result<rustls::ClientConfig, rustls::Error> {
    let mut provider = rustls::crypto::aws_lc_rs::default_provider();
    provider.kx_groups = vec![rustls::crypto::aws_lc_rs::kx_group::X25519MLKEM768];
    let mut config = rustls::ClientConfig::builder_with_provider(Arc::new(provider))
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_platform_verifier()?
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(config)
}

/// The HTTP proxy this machine's environment names for `host`, if any.
fn proxy_for(host: &str, env: impl Fn(&str) -> Option<String>) -> Option<Url> {
    let either = |name: &str| env(name).or_else(|| env(&name.to_uppercase())).filter(|v| !v.is_empty());
    let skipped = either("no_proxy").is_some_and(|list| {
        list.split(',').map(|n| n.trim().trim_start_matches('.')).any(|n| {
            n == "*" || (!n.is_empty() && (host == n || host.strip_suffix(n).is_some_and(|h| h.ends_with('.'))))
        })
    });
    let proxy = either("https_proxy").or_else(|| either("all_proxy")).filter(|_| !skipped)?;
    let proxy = if proxy.contains("://") { proxy } else { format!("http://{proxy}") };
    Url::parse(&proxy).ok().filter(|u| u.scheme() == "http")
}

async fn through(proxy: &Url, host: &str, port: u16) -> Result<TcpStream, DialError> {
    use base64::Engine as _;
    let name = format!("{}:{}", proxy.host_str().unwrap_or_default(), proxy.port_or_known_default().unwrap_or(80));
    let unreachable = |e: std::io::Error| DialError::Unreachable(name.clone(), e.to_string());
    let mut tcp = TcpStream::connect(&name).await.map_err(unreachable)?;
    let mut ask = format!("CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n");
    if !proxy.username().is_empty() {
        let plain = |s: &str| percent_decoded(s);
        let user = format!("{}:{}", plain(proxy.username()), plain(proxy.password().unwrap_or_default()));
        let user = base64::engine::general_purpose::STANDARD.encode(user);
        ask.push_str(&format!("Proxy-Authorization: Basic {user}\r\n"));
    }
    ask.push_str("\r\n");
    tcp.write_all(ask.as_bytes()).await.map_err(unreachable)?;
    // byte by byte to the end of its head: what follows is the edge's
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") && head.len() < 16 * 1024 {
        head.push(tcp.read_u8().await.map_err(unreachable)?);
    }
    let first = String::from_utf8_lossy(&head).lines().next().unwrap_or_default().to_string();
    if first.split(' ').nth(1) == Some("200") { Ok(tcp) } else { Err(DialError::Proxy(name, first)) }
}

fn percent_decoded(s: &str) -> String {
    url::form_urlencoded::parse(format!("x={}", s.replace('+', "%2B")).as_bytes())
        .next()
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default()
}

/// Dials the edge once. A `ws:` address is taken only on this machine, for a delurio that runs here.
async fn dial(edge: &Url, ticket: &str) -> Result<WebSocketStream<Box<dyn Io>>, DialError> {
    let host = edge.host_str().unwrap_or_default().to_string();
    let port = edge.port_or_known_default().unwrap_or(443);
    let bare = host.trim_start_matches('[').trim_end_matches(']').to_string();
    let unreachable = |why: String| DialError::Unreachable(host.clone(), why);
    let tcp = match proxy_for(&bare, |n| std::env::var(n).ok()).filter(|_| edge.scheme() == "wss") {
        Some(proxy) => through(&proxy, &host, port).await?,
        None => TcpStream::connect((bare.as_str(), port)).await.map_err(|e| unreachable(e.to_string()))?,
    };
    let _ = tcp.set_nodelay(true);
    let io: Box<dyn Io> = if edge.scheme() == "wss" {
        let config = tls().map_err(|e| unreachable(e.to_string()))?;
        let name = ServerName::try_from(bare.clone()).map_err(|e| unreachable(e.to_string()))?;
        let stream = tokio_rustls::TlsConnector::from(Arc::new(config)).connect(name, tcp).await;
        Box::new(stream.map_err(|e| tls_error(&host, &e))?)
    } else {
        Box::new(tcp)
    };
    let request = Request::builder()
        .uri(edge.as_str())
        .header("Host", if edge.port().is_some() { format!("{host}:{port}") } else { host.clone() })
        .header("Connection", "Upgrade")
        .header("Upgrade", "websocket")
        .header("Sec-WebSocket-Version", "13")
        .header("Sec-WebSocket-Key", tungstenite::handshake::client::generate_key())
        .header("Sec-WebSocket-Protocol", PROTOCOL)
        .header("Authorization", format!("Bearer {ticket}"))
        .body(())
        .map_err(|e| unreachable(e.to_string()))?;
    match tokio_tungstenite::client_async(request, io).await {
        Ok((ws, _)) => Ok(ws),
        Err(tungstenite::Error::Http(r)) if r.status() == StatusCode::UNAUTHORIZED => Err(DialError::TicketInvalid),
        Err(tungstenite::Error::Http(r)) => Err(DialError::Answered(r.status().as_u16())),
        Err(e) => Err(unreachable(e.to_string())),
    }
}

fn tls_error(host: &str, e: &std::io::Error) -> DialError {
    use rustls::{AlertDescription as Alert, Error as Tls};
    match e.get_ref().and_then(|e| e.downcast_ref::<Tls>()) {
        Some(Tls::InvalidCertificate(why)) => DialError::Certificate(host.into(), format!("{why:?}")),
        Some(
            Tls::PeerIncompatible(_)
            | Tls::AlertReceived(Alert::HandshakeFailure | Alert::ProtocolVersion | Alert::InsufficientSecurity),
        ) => DialError::KeyExchange(host.into()),
        _ => DialError::Unreachable(host.into(), e.to_string()),
    }
}

/// a WebSocket as a stream of bytes: HTTP/2's frames in binary messages, their borders meaning nothing
struct Bytewise<S> {
    ws: WebSocketStream<S>,
    read: Bytes,
    write: BytesMut,
}

/// one message holds this much at most
const MESSAGE: usize = 64 * 1024;

fn broken(e: tungstenite::Error) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::BrokenPipe, e)
}

impl<S: AsyncRead + AsyncWrite + Unpin> Bytewise<S> {
    fn send(&mut self, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        if !self.write.is_empty() {
            ready!(Pin::new(&mut self.ws).poll_ready(cx)).map_err(broken)?;
            let message = Message::Binary(self.write.split().freeze());
            Pin::new(&mut self.ws).start_send(message).map_err(broken)?;
        }
        Poll::Ready(Ok(()))
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> AsyncRead for Bytewise<S> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        while self.read.is_empty() {
            match ready!(Pin::new(&mut self.ws).poll_next(cx)) {
                Some(Ok(Message::Binary(bytes))) => self.read = bytes,
                Some(Ok(Message::Close(_))) | None => return Poll::Ready(Ok(())),
                Some(Ok(_)) => {}
                Some(Err(e)) => return Poll::Ready(Err(broken(e))),
            }
        }
        let n = self.read.len().min(buf.remaining());
        buf.put_slice(&self.read[..n]);
        self.read.advance(n);
        Poll::Ready(Ok(()))
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> AsyncWrite for Bytewise<S> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<std::io::Result<usize>> {
        if self.write.len() >= MESSAGE {
            ready!(self.send(cx))?;
        }
        let n = buf.len().min(MESSAGE);
        self.write.extend_from_slice(&buf[..n]);
        Poll::Ready(Ok(n))
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        ready!(self.send(cx))?;
        Pin::new(&mut self.ws).poll_flush(cx).map_err(broken)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        ready!(self.send(cx))?;
        Pin::new(&mut self.ws).poll_close(cx).map_err(broken)
    }
}

fn plain(status: StatusCode) -> Response<()> {
    let mut r = Response::new(());
    *r.status_mut() = status;
    r
}

type Respond = h2::server::SendResponse<Bytes>;

/// Opens an address of the list from this machine. A name is resolved here, and what it resolves to is held to
/// `forbidden` before it is dialled, so a name that points at a metadata address reaches nothing.
async fn open(address: &Address) -> Result<TcpStream, StatusCode> {
    let found = timeout(APP_TIME, tokio::net::lookup_host((address.host.as_str(), address.port))).await;
    let found: Vec<_> = found.map_err(|_| StatusCode::GATEWAY_TIMEOUT)?.map_err(|_| StatusCode::BAD_GATEWAY)?.collect();
    let may: Vec<_> = found.into_iter().filter(|a| !forbidden(a.ip())).collect();
    if may.is_empty() {
        return Err(StatusCode::FORBIDDEN);
    }
    let mut last = StatusCode::BAD_GATEWAY;
    for a in may {
        match timeout(APP_TIME, TcpStream::connect(a)).await {
            Ok(Ok(tcp)) => {
                let _ = tcp.set_nodelay(true);
                return Ok(tcp);
            }
            Ok(Err(_)) => last = StatusCode::BAD_GATEWAY,
            Err(_) => last = StatusCode::GATEWAY_TIMEOUT,
        }
    }
    Err(last)
}

async fn send(stream: &mut SendStream<Bytes>, mut data: Bytes) -> Result<(), h2::Error> {
    while !data.is_empty() {
        stream.reserve_capacity(data.len());
        match std::future::poll_fn(|cx| stream.poll_capacity(cx)).await {
            Some(Ok(n)) => stream.send_data(data.split_to(n.min(data.len())), false)?,
            Some(Err(e)) => return Err(e),
            None => return Err(h2::Reason::CANCEL.into()),
        }
    }
    Ok(())
}

/// a browser's connection and the app's, joined until either is cut
async fn join(tcp: TcpStream, mut from: RecvStream, mut to: SendStream<Bytes>) {
    let (mut app_out, mut app_in) = tcp.into_split();
    let up = async {
        while let Some(chunk) = from.data().await {
            let chunk = chunk.map_err(|_| ())?;
            app_in.write_all(&chunk).await.map_err(|_| ())?;
            from.flow_control().release_capacity(chunk.len()).map_err(|_| ())?;
        }
        app_in.shutdown().await.map_err(|_| ())
    };
    let down = async {
        let mut buf = BytesMut::with_capacity(MESSAGE);
        loop {
            buf.reserve(MESSAGE);
            if app_out.read_buf(&mut buf).await.map_err(|_| ())? == 0 {
                return to.send_data(Bytes::new(), true).map_err(|_| ());
            }
            send(&mut to, buf.split().freeze()).await.map_err(|_| ())?;
        }
    };
    if tokio::try_join!(up, down).is_err() {
        to.send_reset(h2::Reason::CANCEL);
    }
}

async fn connect(home: &Home, request: Request<RecvStream>, mut respond: Respond) {
    let authority = request.uri().authority().map(ToString::to_string).unwrap_or_default();
    let opened = match home.allowed.find(&authority) {
        Some(address) => open(address).await,
        None => Err(StatusCode::FORBIDDEN),
    };
    match opened {
        Ok(tcp) => {
            if let Ok(to) = respond.send_response(plain(StatusCode::OK), false) {
                join(tcp, request.into_body(), to).await;
            }
        }
        Err(status) => {
            let _ = respond.send_response(plain(status), true);
        }
    }
}

async fn body(mut from: RecvStream) -> Result<Vec<u8>, StatusCode> {
    let mut out = Vec::new();
    while let Some(chunk) = from.data().await {
        let chunk = chunk.map_err(|_| StatusCode::BAD_REQUEST)?;
        if out.len() + chunk.len() > MAX_BODY {
            return Err(StatusCode::PAYLOAD_TOO_LARGE);
        }
        out.extend_from_slice(&chunk);
        let _ = from.flow_control().release_capacity(chunk.len());
    }
    Ok(out)
}

async fn answer(home: &Home, request: Request<RecvStream>, mut respond: Respond, stop: CancellationToken) {
    let path = request.uri().path().to_string();
    if request.method() != Method::POST {
        let _ = respond.send_response(plain(StatusCode::METHOD_NOT_ALLOWED), true);
        return;
    }
    let asked = match body(request.into_body()).await {
        Ok(b) => b,
        Err(status) => {
            let _ = respond.send_response(plain(status), true);
            return;
        }
    };
    // the engine takes its request back (a walk stopped): the command it asked for ends with it
    let mine = stop.child_token();
    let _over = mine.clone().drop_guard();
    let answered = {
        let work = home.answer(&path, &asked, &mine);
        tokio::pin!(work);
        tokio::select! {
            a = &mut work => a,
            _ = std::future::poll_fn(|cx| respond.poll_reset(cx)) => {
                mine.cancel();
                work.await;
                return;
            }
        }
    };
    let status = StatusCode::from_u16(answered.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    if let Ok(mut to) = respond.send_response(plain(status), answered.body.is_empty())
        && !answered.body.is_empty()
        && send(&mut to, answered.body.into()).await.is_ok()
    {
        let _ = to.send_data(Bytes::new(), true);
    }
}

/// Answers one connection of the edge's until it closes or `stop`.
async fn serve<S>(home: &Arc<Home>, io: S, stop: &CancellationToken) -> Result<(), h2::Error>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut connection = h2::server::Builder::new()
        .initial_connection_window_size(WINDOW)
        .initial_window_size(STREAM_WINDOW)
        .max_concurrent_streams(MAX_STREAMS)
        .max_header_list_size(16 * 1024)
        .handshake::<_, Bytes>(io)
        .await?;
    let mut ping = connection.ping_pong().expect("a connection's ping is taken once");
    let alive = async {
        loop {
            tokio::time::sleep(PING_EVERY).await;
            match timeout(PING_TIME, ping.ping(h2::Ping::opaque())).await {
                Ok(Ok(_)) => {}
                _ => return,
            }
        }
    };
    tokio::pin!(alive);
    let mut streams = JoinSet::new();
    let commands = stop.child_token();
    let ended = loop {
        tokio::select! {
            next = connection.accept() => match next {
                Some(Ok((request, respond))) => {
                    let (home, commands) = (home.clone(), commands.clone());
                    streams.spawn(async move {
                        if request.method() == Method::CONNECT {
                            connect(&home, request, respond).await;
                        } else {
                            answer(&home, request, respond, commands).await;
                        }
                    });
                }
                Some(Err(e)) => break Err(e),
                None => break Ok(()),
            },
            Some(_) = streams.join_next() => {}
            () = &mut alive => break Ok(()),
            () = stop.cancelled() => break Ok(()),
        }
    };
    if stop.is_cancelled() {
        // said, not only cut: the edge ends the run at once, where it would wait a minute for a cut one
        connection.abrupt_shutdown(h2::Reason::NO_ERROR);
        let _ = timeout(Duration::from_secs(2), std::future::poll_fn(|cx| connection.poll_closed(cx))).await;
    }
    // the connection is gone, and what it asked for ends with it: a command is given its SIGTERM's grace
    drop(connection);
    commands.cancel();
    let _ = timeout(Duration::from_secs(8), async { while streams.join_next().await.is_some() {} }).await;
    ended
}

/// Keeps the tunnel open until `stop`: dials, answers, and dials again with the same ticket when it drops. `opened` is
/// told each time it is up.
///
/// # Errors
/// When it cannot be opened at all, or stays down for a minute.
pub async fn keep_open(
    home: Arc<Home>,
    edge: Url,
    ticket: String,
    stop: CancellationToken,
    opened: impl Fn(bool),
) -> Result<(), TunnelError> {
    let mut ever = false;
    let mut down = Instant::now();
    let mut wait = Duration::from_millis(250);
    loop {
        let dialled = tokio::select! {
            d = timeout(DIAL_TIME, dial(&edge, &ticket)) => d,
            () = stop.cancelled() => return Ok(()),
        };
        let host = || edge.host_str().unwrap_or_default().to_string();
        match dialled.unwrap_or_else(|_| Err(DialError::Unreachable(host(), "it took too long".into()))) {
            Ok(ws) => {
                opened(ever);
                ever = true;
                let io = Bytewise { ws, read: Bytes::new(), write: BytesMut::new() };
                let up = Instant::now();
                // why it closed changes nothing: it is dialled again
                let _ = serve(&home, io, &stop).await;
                if stop.is_cancelled() {
                    return Ok(());
                }
                down = Instant::now();
                // an edge that takes the connection and drops it at once is not dialled in a tight loop
                if up.elapsed() > Duration::from_secs(5) {
                    wait = Duration::from_millis(250);
                }
            }
            // the old connection may still count as open at the edge for a moment after it dropped here
            Err(e) if ever && (e.may_pass() || matches!(e, DialError::TicketInvalid)) => {
                if down.elapsed() >= LOST_AFTER {
                    return Err(TunnelError::Lost(e));
                }
            }
            Err(e) if !e.may_pass() || down.elapsed() >= DIAL_TIME => return Err(e.into()),
            Err(_) => {}
        }
        tokio::select! {
            () = tokio::time::sleep(wait) => {}
            () = stop.cancelled() => return Ok(()),
        }
        wait = (wait * 2).min(Duration::from_secs(5));
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::collections::HashMap;

    use tokio::net::TcpListener;
    use tokio::sync::mpsc;

    use super::*;
    use crate::allow::Allowed;
    use crate::binding::Binding;
    use crate::home::Event;
    use crate::testing::Folder;

    /// an app that answers each connection with what it was sent, in capitals, and closes
    async fn app() -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut c, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = [0; 5];
                    c.read_exact(&mut buf).await.unwrap();
                    c.write_all(&buf.to_ascii_uppercase()).await.unwrap();
                });
            }
        });
        port
    }

    struct Edge {
        listener: TcpListener,
        url: Url,
    }
    type Client = h2::client::SendRequest<Bytes>;

    impl Edge {
        async fn new() -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = Url::parse(&format!("ws://127.0.0.1:{}/", listener.local_addr().unwrap().port())).unwrap();
            Self { listener, url }
        }
        /// the next connection a CLI opens: the edge is HTTP/2's client on it
        #[expect(clippy::result_large_err, reason = "the callback's type is tungstenite's")]
        async fn accept(&self) -> (Client, tokio::task::JoinHandle<()>) {
            use tungstenite::handshake::server::{Request, Response};
            let (tcp, _) = self.listener.accept().await.unwrap();
            let check = |r: &Request, mut a: Response| {
                assert_eq!(r.headers()["authorization"], "Bearer t1");
                assert_eq!(r.headers()["sec-websocket-protocol"], PROTOCOL);
                a.headers_mut().insert("sec-websocket-protocol", PROTOCOL.parse().unwrap());
                Ok(a)
            };
            let ws = tokio_tungstenite::accept_hdr_async(tcp, check).await.unwrap();
            let io = Bytewise { ws, read: Bytes::new(), write: BytesMut::new() };
            let (client, connection) = h2::client::handshake(io).await.unwrap();
            let task = tokio::spawn(async move {
                let _ = connection.await;
            });
            (client.ready().await.unwrap(), task)
        }
    }

    async fn through_tunnel(client: &Client, authority: &str) -> (StatusCode, Vec<u8>) {
        let request = Request::builder().method(Method::CONNECT).uri(authority).body(()).unwrap();
        let (response, mut to) = client.clone().send_request(request, false).unwrap();
        let response = response.await.unwrap();
        let status = response.status();
        if status == StatusCode::OK {
            to.send_data(Bytes::from_static(b"hello"), false).unwrap();
        }
        (status, body(response.into_body()).await.unwrap())
    }

    fn home(port: u16, f: &Folder) -> (Arc<Home>, mpsc::Receiver<Event>) {
        f.write(
            "b.binding.yaml",
            "kind: binding\nflow: x\nevents: { GO: [{ run: [sh, -c, 'touch started; sleep 60; touch ended'] }] }\n",
        );
        let binding = Binding::read(&f.path("b.binding.yaml")).unwrap();
        let allowed = Allowed::new([Address { host: "localhost".into(), port }]).unwrap();
        let (tx, rx) = mpsc::channel(8);
        (Arc::new(Home::new(allowed, HashMap::from([("b".to_string(), binding)]), tx)), rx)
    }

    #[tokio::test]
    async fn only_the_listed_address_is_reached_and_a_dropped_tunnel_comes_back() {
        let (port, other, f, edge) = (app().await, app().await, Folder::with(&[]), Edge::new().await);
        let (home, _events) = home(port, &f);
        let stop = CancellationToken::new();
        let kept = tokio::spawn(keep_open(home, edge.url.clone(), "t1".into(), stop.clone(), |_| {}));
        let (client, connection) = edge.accept().await;
        assert_eq!(through_tunnel(&client, &format!("localhost:{port}")).await, (StatusCode::OK, b"HELLO".to_vec()));
        for no in [format!("localhost:{other}"), format!("127.0.0.1:{port}"), "169.254.169.254:80".into()] {
            assert_eq!(through_tunnel(&client, &no).await.0, StatusCode::FORBIDDEN, "{no}");
        }
        // cut, and dialled again with the same ticket
        connection.abort();
        drop(client);
        let (client, _connection) = timeout(Duration::from_secs(20), edge.accept()).await.expect("it dials again");
        assert_eq!(through_tunnel(&client, &format!("localhost:{port}")).await.0, StatusCode::OK);
        stop.cancel();
        assert!(kept.await.unwrap().is_ok());
    }

    #[tokio::test]
    async fn a_request_taken_back_ends_its_command() {
        let (f, edge) = (Folder::with(&[]), Edge::new().await);
        let (home, _events) = home(1, &f);
        let stop = CancellationToken::new();
        let _kept = tokio::spawn(keep_open(home, edge.url.clone(), "t1".into(), stop.clone(), |_| {}));
        let (client, _connection) = edge.accept().await;
        let asked = serde_json::json!({ "binding": "b", "number": 0, "walk": "a1" }).to_string();
        let request = Request::builder().method(Method::POST).uri("http://home/v1/command").body(()).unwrap();
        let (_response, mut to) = client.clone().send_request(request, false).unwrap();
        to.send_data(asked.into(), false).unwrap();
        to.send_data(Bytes::new(), true).unwrap();
        while !f.path("started").exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        to.send_reset(h2::Reason::CANCEL);
        // its group is gone: no process of this test's folder is left asleep
        let left = || {
            std::fs::read_dir("/proc")
                .unwrap()
                .flatten()
                .any(|p| std::fs::read_link(p.path().join("cwd")).is_ok_and(|c| c == f.path("")))
        };
        let until = Instant::now() + Duration::from_secs(20);
        while left() && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(!left() && !f.path("ended").exists());
        stop.cancel();
    }

    #[tokio::test]
    async fn a_refused_ticket_is_not_tried_again() {
        let (f, listener) = (Folder::with(&[]), TcpListener::bind("127.0.0.1:0").await.unwrap());
        let url = Url::parse(&format!("ws://{}/", listener.local_addr().unwrap())).unwrap();
        tokio::spawn(async move {
            let (mut c, _) = listener.accept().await.unwrap();
            let _ = c.read(&mut [0; 2048]).await;
            c.write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n").await.unwrap();
        });
        let (home, _events) = home(1, &f);
        let ended = keep_open(home, url, "t1".into(), CancellationToken::new(), |_| {}).await;
        assert!(matches!(ended, Err(TunnelError::Dial(DialError::TicketInvalid))), "{ended:?}");
    }

    /// A TLS server with a certificate of its own: whether a hello offers anything but X25519MLKEM768 is read off it.
    #[test]
    fn the_hello_offers_one_key_exchange_and_tls_1_3_alone() {
        let config = tls().unwrap();
        let groups: Vec<_> = config.crypto_provider().kx_groups.iter().map(|g| g.name()).collect();
        assert_eq!(groups, [rustls::NamedGroup::X25519MLKEM768]);
        let name = ServerName::try_from("tunnel.delur.io").unwrap();
        let mut c = rustls::ClientConnection::new(Arc::new(config), name).unwrap();
        let mut hello = Vec::new();
        c.write_tls(&mut hello).unwrap();
        // supported_versions (43) holds 0x0304 alone; supported_groups (10) holds 0x11ec alone
        let has = |b: &[u8]| hello.windows(b.len()).any(|w| w == b);
        assert!(has(&[0, 43, 0, 3, 2, 3, 4]), "versions");
        assert!(has(&[0, 10, 0, 4, 0, 2, 0x11, 0xec]), "groups");
    }

    #[test]
    fn the_environment_s_proxy_is_used_unless_it_leaves_the_host_out() {
        let env = |pairs: &'static [(&str, &str)]| {
            move |n: &str| pairs.iter().find(|(k, _)| *k == n).map(|(_, v)| v.to_string())
        };
        let host = "tunnel.delur.io";
        assert_eq!(proxy_for(host, env(&[])), None);
        let p = proxy_for(host, env(&[("HTTPS_PROXY", "proxy.corp:3128")])).unwrap();
        assert_eq!((p.host_str(), p.port()), (Some("proxy.corp"), Some(3128)));
        for no in ["delur.io", ".delur.io", "a, tunnel.delur.io", "*"] {
            let env = |n: &str| match n {
                "https_proxy" => Some("http://p:1".to_string()),
                "no_proxy" => Some(no.to_string()),
                _ => None,
            };
            assert_eq!(proxy_for(host, env), None, "{no}");
        }
    }
}
