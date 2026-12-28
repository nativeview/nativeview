//! Native WebSocket worker. All protocol framing and fragment assembly is tungstenite's.
use crate::{Options, spec::*, valid_close};
use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use nativeview_abi::NvModStatus as Status;
use nativeview_http::{SsrfPolicy, is_loopback_ip, validate_resolved_addrs};
use std::collections::HashMap;
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::Duration;
use tokio::net::{TcpStream, lookup_host};
use tokio::{
    runtime::{Handle, Runtime},
    sync::mpsc,
    time::{sleep, timeout},
};
use tokio_tungstenite::{
    Connector, MaybeTlsStream, WebSocketStream, client_async_tls_with_config,
    tungstenite::{
        Message, Utf8Bytes, client::IntoClientRequest, handshake::client::Request,
        http::HeaderValue, protocol::CloseFrame,
    },
};

/// A complete message or a connection lifecycle change.
#[derive(Debug)]
pub enum Event {
    Opened,
    Text(Utf8Bytes),
    Binary(Bytes),
    Reconnecting { attempt: u32, delay_ms: u32 },
    Closed { code: u16, reason: Utf8Bytes },
}

fn handshake(options: &Options) -> Result<Request, Status> {
    options.validate()?;
    let endpoint = url::Url::parse(&options.url).map_err(|_| Status::InvalidArg)?;
    let mut request = endpoint
        .as_str()
        .into_client_request()
        .map_err(|_| Status::InvalidArg)?;
    for (name, value) in [
        ("origin", &options.origin),
        ("authorization", &options.authorization),
    ] {
        if let Some(value) = value {
            let mut field = HeaderValue::from_str(value).map_err(|_| Status::InvalidArg)?;
            field.set_sensitive(name == "authorization");
            request.headers_mut().insert(name, field);
        }
    }
    Ok(request)
}

struct Endpoint {
    request: Request,
    policy: SsrfPolicy,
    tls: Option<Arc<rustls::ClientConfig>>,
}

impl Endpoint {
    async fn dial(&self) -> Result<WebSocketStream<MaybeTlsStream<TcpStream>>, Status> {
        let uri = self.request.uri();
        let host = uri
            .host()
            .ok_or(Status::InvalidArg)?
            .trim_matches(['[', ']']);
        let encrypted = uri.scheme_str() == Some("wss");
        let port = uri.port_u16().unwrap_or(if encrypted { 443 } else { 80 });
        let addresses: Vec<_> = lookup_host((host, port))
            .await
            .map_err(|_| Status::IoError)?
            .collect();
        validate_resolved_addrs(host, &addresses, self.policy)
            .map_err(|_| Status::PermissionDenied)?;
        if !encrypted
            && self.request.headers().contains_key("authorization")
            && !addresses.iter().all(|addr| is_loopback_ip(addr.ip()))
        {
            return Err(Status::PermissionDenied);
        }
        // Only use the addresses just checked. Retain the DNS name in the TLS handshake.
        let tcp = TcpStream::connect(&addresses[..])
            .await
            .map_err(|_| Status::IoError)?;
        if encrypted && self.tls.is_none() {
            static INSTALL: std::sync::Once = std::sync::Once::new();
            INSTALL.call_once(|| {
                let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
            });
        }
        let connector = self.tls.clone().map(Connector::Rustls);
        client_async_tls_with_config(self.request.clone(), tcp, None, connector)
            .await
            .map(|(socket, _)| socket)
            .map_err(|_| Status::IoError)
    }
}

const CAPACITY: usize = 32;
const IO_TIMEOUT: Duration = Duration::from_secs(30);

struct Sender {
    commands: mpsc::Sender<Message>,
    open: Arc<AtomicBool>,
    closing: bool,
}

impl Sender {
    fn send(&self, message: Message) -> Result<(), Status> {
        // Reserve one queue slot so a close always follows accepted messages.
        if self.closing || !self.open.load(Ordering::Acquire) || self.commands.capacity() <= 1 {
            return Err(Status::IoError);
        }
        self.commands.try_send(message).map_err(|_| Status::IoError)
    }

    fn close(&mut self, code: u16, reason: String) -> Result<(), Status> {
        if !valid_close(code, &reason) {
            return Err(Status::InvalidArg);
        }
        if self.closing {
            return Ok(());
        }
        let frame = CloseFrame {
            code: code.into(),
            reason: reason.into(),
        };
        self.commands
            .try_send(Message::Close(Some(frame)))
            .map_err(|_| Status::IoError)?;
        self.closing = true;
        Ok(())
    }
}

/// A bounded, asynchronous stream of complete WebSocket messages.
/// Dropping the handle cancels the worker, including a pending retry.
pub struct Client {
    sender: Sender,
    events: mpsc::Receiver<Event>,
}

impl Client {
    /// Start connecting on the current Tokio runtime.
    pub fn connect(options: Options) -> Result<Self, Status> {
        Self::on_current_runtime(options, None)
    }

    /// Use a caller-configured trust store or client identity for a secure connection.
    pub fn connect_with_tls(
        options: Options,
        tls: Arc<rustls::ClientConfig>,
    ) -> Result<Self, Status> {
        if !options
            .url
            .get(..6)
            .is_some_and(|s| s.eq_ignore_ascii_case("wss://"))
        {
            return Err(Status::InvalidArg);
        }
        Self::on_current_runtime(options, Some(tls))
    }

    fn on_current_runtime(
        options: Options,
        tls: Option<Arc<rustls::ClientConfig>>,
    ) -> Result<Self, Status> {
        Self::start(
            options,
            &Handle::try_current().map_err(|_| Status::InternalError)?,
            tls,
        )
    }

    fn start(
        options: Options,
        runtime: &Handle,
        tls: Option<Arc<rustls::ClientConfig>>,
    ) -> Result<Self, Status> {
        let endpoint = Endpoint {
            request: handshake(&options)?,
            policy: options.address_policy(),
            tls,
        };
        let (commands, rx) = mpsc::channel(CAPACITY + 1);
        let (tx, events) = mpsc::channel(CAPACITY);
        let open = Arc::<AtomicBool>::default();
        let state = open.clone();
        runtime.spawn(async move {
            tokio::select! {
                ()=tx.closed()=>{},
                ()=run(endpoint,options.retry,&tx,rx,&state)=>{},
            }
        });
        Ok(Self {
            sender: Sender {
                commands,
                open,
                closing: false,
            },
            events,
        })
    }

    /// Wait for a message, returning None after the final close.
    pub async fn next(&mut self) -> Option<Event> {
        self.events.recv().await
    }
    /// Transfer the UTF-8 allocation to the writer.
    pub fn text(&mut self, text: String) -> Result<(), Status> {
        self.sender.send(Message::Text(text.into()))
    }
    /// Hand off a complete binary message without copying its payload.
    pub fn binary(&mut self, bytes: Bytes) -> Result<(), Status> {
        self.sender.send(Message::Binary(bytes))
    }
    /// Close after any accepted messages or interrupt a pending connection.
    pub fn close(&mut self, code: u16, reason: String) -> Result<(), Status> {
        self.sender.close(code, reason)
    }
}

fn closed(frame: Option<CloseFrame>) -> Event {
    match frame {
        Some(f) => Event::Closed {
            code: f.code.into(),
            reason: f.reason,
        },
        None => Event::Closed {
            code: 1005,
            reason: Utf8Bytes::default(),
        },
    }
}

async fn run(
    endpoint: Endpoint,
    retry: Option<SocketRetry>,
    tx: &mpsc::Sender<Event>,
    mut rx: mpsc::Receiver<Message>,
    open: &AtomicBool,
) {
    let mut attempt = 0;
    let end = 'connect: loop {
        let result = tokio::select! {
            biased;
            cmd=rx.recv()=>match cmd{
                Some(Message::Close(frame))=>break closed(frame),
                None=>return,
                _=>continue,
            },
            result=timeout(IO_TIMEOUT,endpoint.dial())=>result,
        };
        if matches!(result, Ok(Err(Status::PermissionDenied))) {
            break Event::Closed {
                code: 1006,
                reason: "endpoint denied".into(),
            };
        }
        if let Ok(Ok(mut socket)) = result {
            open.store(true, Ordering::Release);
            if tx.send(Event::Opened).await.is_err() {
                return;
            }
            loop {
                let event = tokio::select! {
                    cmd=rx.recv()=>match cmd{
                        None=>return,
                        Some(Message::Close(frame))=>{
                            let _=timeout(IO_TIMEOUT,socket.close(frame.clone())).await;
                            break 'connect closed(frame)
                        }
                        Some(message)=>{
                            if !matches!(timeout(IO_TIMEOUT,socket.send(message)).await,Ok(Ok(()))){break}
                            continue
                        }
                    },
                    incoming=socket.next()=>match incoming{
                        Some(Ok(Message::Binary(bytes)))=>Event::Binary(bytes),
                        Some(Ok(Message::Text(text)))=>Event::Text(text),
                        Some(Ok(Message::Close(frame)))=>{
                            let _=timeout(IO_TIMEOUT,socket.flush()).await;
                            break 'connect closed(frame)
                        }
                        Some(Ok(_))=>continue,
                        _=>break,
                    }
                };
                if tx.send(event).await.is_err() {
                    return;
                }
            }
        }
        open.store(false, Ordering::Release);
        // A message accepted by the previous connection must never be
        // repeated on a fresh socket. Preserve a concurrent close request.
        while let Ok(message) = rx.try_recv() {
            if let Message::Close(frame) = message {
                break 'connect closed(frame);
            }
        }
        let Some(delay_ms) = retry
            .as_ref()
            .and_then(|r| r.delay(attempt, getrandom::u32().unwrap_or_default()))
        else {
            break Event::Closed {
                code: 1006,
                reason: "connection lost".into(),
            };
        };
        attempt += 1;
        if tx
            .send(Event::Reconnecting { attempt, delay_ms })
            .await
            .is_err()
        {
            return;
        }
        let delay = sleep(Duration::from_millis(delay_ms.into()));
        tokio::pin!(delay);
        loop {
            tokio::select! {
                cmd=rx.recv()=>match cmd{
                    Some(Message::Close(frame))=>break 'connect closed(frame),
                    None=>return,
                    _=>continue,
                },
                ()=&mut delay=>break,
            }
        }
    };
    open.store(false, Ordering::Release);
    let _ = tx.send(end).await;
}

/// Direct-FFI service. The event pump never holds a registry lock while calling application code.
#[derive(Default)]
pub struct Service {
    sockets: Arc<Mutex<HashMap<u64, Sender>>>,
}

impl WebSocketHybrid for Service {
    fn connect(&mut self, options: SocketOptions) -> Result<u64, Status> {
        static RUNTIME: OnceLock<std::io::Result<Runtime>> = OnceLock::new();
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let runtime = RUNTIME
            .get_or_init(|| {
                tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .build()
            })
            .as_ref()
            .map_err(|_| Status::InternalError)?;
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let Client { sender, mut events } = Client::start(options, runtime.handle(), None)?;
        self.sockets
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id, sender);
        let sockets = Arc::downgrade(&self.sockets);
        runtime.spawn(async move {
            while let Some(event) = events.recv().await {
                if sockets.strong_count() == 0 {
                    break;
                }
                match event {
                    Event::Opened => {
                        let _ = push_web_socket_opened(id);
                    }
                    Event::Text(text) => {
                        let _ = push_web_socket_text(id, text.as_str());
                    }
                    Event::Binary(data) => {
                        let _ = push_web_socket_binary(id, &data);
                    }
                    Event::Reconnecting { attempt, delay_ms } => {
                        let _ = push_web_socket_reconnecting(id, attempt, delay_ms);
                    }
                    Event::Closed { code, reason } => {
                        let _ = push_web_socket_closed(id, code, reason.as_str());
                    }
                }
            }
            if let Some(sockets) = sockets.upgrade() {
                sockets
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&id);
            }
        });
        Ok(id)
    }

    fn send_text(&mut self, socket: u64, text: &str) -> Result<(), Status> {
        self.sockets
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&socket)
            .ok_or(Status::NotFound)?
            .send(Message::text(text))
    }

    fn send_binary(&mut self, socket: u64, message: SocketBinary) -> Result<(), Status> {
        self.sockets
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&socket)
            .ok_or(Status::NotFound)?
            .send(Message::binary(message.data))
    }

    fn close(&mut self, socket: u64, code: u16, reason: &str) -> Result<(), Status> {
        self.sockets
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_mut(&socket)
            .ok_or(Status::NotFound)?
            .close(code, reason.into())
    }
}

impl Service {
    /// Bind the native worker to the runtime's generated service router.
    pub fn runtime_handle(self) -> nativeview_abi::RustServiceHandle {
        crate::runtime_handle(self)
    }
}
