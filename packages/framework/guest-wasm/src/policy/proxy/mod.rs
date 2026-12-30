//! Host-owned network capabilities. Only the host sees the credentials, and only the
//! session that received a capability keeps its listener alive.
//!
//! One guest holds at most 64 routes (8 of them video players with a source), 64 MiB of
//! video snapshots and 64 concurrent connection workers across all of its routes.
mod accept;
mod media;
mod mp4;
mod quota;
mod request;
mod sessions;
#[cfg(test)]
mod tests;
mod tunnel;

use std::io::{self, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex, Weak,
    atomic::{AtomicBool, Ordering},
};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use nativeview_http::{ParsedUrl, SsrfPolicy};
use ring::rand::{SecureRandom, SystemRandom};

pub use sessions::PendingRoute;
pub(super) use sessions::Sessions;

use quota::Quota;

type Resolve = fn(&str, u16) -> io::Result<Vec<SocketAddr>>;
/// A connection closes after this long without progress in either direction.
const IDLE: Duration = Duration::from_secs(60);
const MAX_CLIENTS: usize = 32;
/// A request worker parses one head, then relays, fetches or streams a file. TLS certificate
/// verification of a media fetch runs on this stack, so it is larger than a relay's.
const REQUEST_STACK: usize = 256 * 1024;

fn resolve(host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    (host, port).to_socket_addrs().map(Iterator::collect)
}

enum Target {
    Browser {
        realm: String,
        authorization: String,
        resolve: Resolve,
    },
    Media {
        path: String,
        asset: media::Asset,
    },
}

type Sockets = Mutex<Vec<Weak<TcpStream>>>;

fn matches_secret(left: &str, right: &str) -> bool {
    left.len() == right.len()
        && left
            .bytes()
            .zip(right.bytes())
            .fold(0u8, |diff, (a, b)| diff | std::hint::black_box(a ^ b))
            == 0
}

struct State {
    target: Target,
    policy: SsrfPolicy,
    stopped: Arc<AtomicBool>,
    // Keep a reader alive through the wake write even if the accept thread
    // already exited. The embedding host may use the default SIGPIPE action.
    #[cfg(unix)]
    stop_reader: io::PipeReader,
    clients: Sockets,
    upstreams: Sockets,
    dev: Option<ParsedUrl>,
    quota: Arc<Quota>,
    idle: Duration,
}

struct Listener {
    addr: SocketAddr,
    state: Arc<State>,
    worker: Option<JoinHandle<()>>,
    #[cfg(unix)]
    stop_accept: Option<io::PipeWriter>,
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.state.stopped.store(true, Ordering::Release);
        for list in [&self.state.clients, &self.state.upstreams] {
            for socket in list
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .filter_map(Weak::upgrade)
            {
                let _ = socket.shutdown(Shutdown::Both);
            }
        }
        #[cfg(unix)]
        if let Some(mut writer) = self.stop_accept.take() {
            // A concurrent fork on Apple can inherit the writer before CLOEXEC
            // is set, delaying EOF. write_all retries EINTR. A full pipe already
            // wakes poll and a broken pipe has no waiter left to wake.
            let _ = writer.write_all(&[1]);
        }
        if let Some(worker) = self.worker.take() {
            // A retry can park if even the stop-pipe poll ran out of resources.
            worker.thread().unpark();
            #[cfg(not(unix))]
            // A blocking accept still needs a connection. Don't join if every wake failed.
            if !(0..3).any(|_| {
                worker.is_finished()
                    || TcpStream::connect_timeout(&self.addr, Duration::from_millis(100)).is_ok()
            }) {
                return;
            }
            let _ = worker.join();
        }
    }
}

fn token() -> io::Result<String> {
    let mut bytes = [0u8; 18];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| io::Error::other("OS randomness unavailable"))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

impl Listener {
    fn browser(
        origin: &str,
        dev: Option<ParsedUrl>,
        resolve: Resolve,
        quota: Arc<Quota>,
        idle: Duration,
    ) -> io::Result<(Self, String)> {
        let realm = token()?;
        let login = format!("guest:{}", token()?);
        let authorization = format!("Basic {}", STANDARD.encode(&login));
        let target = Target::Browser {
            realm: realm.clone(),
            authorization,
            resolve,
        };
        let listener = Self::start(target, SsrfPolicy::BlockNonGlobal, dev, quota, idle)?;
        // A URI is outside the partition-name grammar. Hosts without proxy support
        // reject it instead of silently constructing a directly connected WebView.
        let uri = format!("http://{login}@{}/{realm}/{origin}", listener.addr);
        Ok((listener, uri))
    }

    fn media(
        source: media::Source,
        policy: SsrfPolicy,
        quota: Arc<Quota>,
        spill: Option<PathBuf>,
    ) -> io::Result<(Self, String)> {
        let path = format!("/{}/media.mp4", token()?);
        let target = Target::Media {
            path: path.clone(),
            asset: media::Asset::new(source, spill),
        };
        let listener = Self::start(target, policy, None, quota, IDLE)?;
        let uri = format!("http://{}{path}", listener.addr);
        Ok((listener, uri))
    }

    fn start(
        target: Target,
        policy: SsrfPolicy,
        dev: Option<ParsedUrl>,
        quota: Arc<Quota>,
        idle: Duration,
    ) -> io::Result<Self> {
        let socket = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let addr = socket.local_addr()?;
        #[cfg(unix)]
        let (stop_reader, stop_accept) = accept::prepare(&socket)?;
        let state = Arc::new(State {
            target,
            policy,
            stopped: Arc::new(AtomicBool::new(false)),
            #[cfg(unix)]
            stop_reader,
            clients: Mutex::default(),
            upstreams: Mutex::default(),
            dev,
            quota,
            idle,
        });
        let owner = state.clone();
        let worker = thread::Builder::new()
            .name("guest-proxy".into())
            .spawn(move || {
                #[cfg(unix)]
                let events = accept::incoming(socket, &owner.stop_reader);
                #[cfg(not(unix))]
                let events = socket.incoming();
                let incoming = accept::connections(events, |delay| {
                    #[cfg(unix)]
                    if !accept::backoff(&owner.stop_reader, delay) {
                        return false;
                    }
                    #[cfg(not(unix))]
                    thread::park_timeout(delay);
                    !owner.stopped.load(Ordering::Acquire)
                });
                for connection in incoming {
                    if owner.stopped.load(Ordering::Acquire) {
                        break;
                    }
                    let stream = Arc::new(connection);
                    // One guest cannot exhaust host threads through many routes.
                    let Some(worker) = owner.quota.worker() else {
                        let _ = stream.shutdown(Shutdown::Both);
                        continue;
                    };
                    if !owner.track(&stream, &owner.clients) {
                        continue;
                    }
                    let session = owner.clone();
                    let _ = thread::Builder::new()
                        .name("guest-request".into())
                        .stack_size(REQUEST_STACK)
                        .spawn(move || {
                            let _ = session.serve(&stream);
                            // A client observing EOF can immediately close this route and
                            // retry elsewhere. Release our snapshot owner and slot first.
                            drop(session);
                            drop(worker);
                            drop(stream);
                        });
                }
            })?;
        Ok(Self {
            addr,
            state,
            worker: Some(worker),
            #[cfg(unix)]
            stop_accept: Some(stop_accept),
        })
    }
}

impl State {
    fn track(&self, stream: &Arc<TcpStream>, list: &Sockets) -> bool {
        let mut sockets = list.lock().unwrap_or_else(|e| e.into_inner());
        sockets.retain(|socket| socket.strong_count() > 0);
        if self.stopped.load(Ordering::Acquire) || sockets.len() >= MAX_CLIENTS {
            return false;
        }
        sockets.push(Arc::downgrade(stream));
        true
    }

    fn serve(&self, mut client: &TcpStream) -> io::Result<()> {
        client.set_write_timeout(Some(self.idle))?;
        let Ok(head) = request::read_head(client) else {
            return reject(client, "400 Bad Request");
        };
        let Some(req) = request::Request::parse(&head) else {
            return reject(client, "400 Bad Request");
        };
        match &self.target {
            Target::Browser {
                realm,
                authorization,
                resolve,
            } => {
                if !matches_secret(req.auth.unwrap_or(""), authorization) {
                    return write!(
                        client,
                        "HTTP/1.1 407 Proxy Authentication Required\r\nProxy-Authenticate: Basic realm=\"{realm}\"\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
                    );
                }
                if req.method == "CONNECT" {
                    return self.tunnel(client, &req, *resolve);
                }
                media::forward(self, client, &req)
            }
            Target::Media { path, asset } => {
                if !matches_secret(req.target, path) || req.host != client.local_addr()?.to_string()
                {
                    return reject(client, "403 Forbidden");
                }
                asset.serve(self, client, &req)
            }
        }
    }
}

fn reject(mut client: &TcpStream, status: &str) -> io::Result<()> {
    write!(
        client,
        "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
    )
}
