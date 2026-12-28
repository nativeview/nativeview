//! A player sees a random, immutable byte resource. A range response, redirect or
//! playlist must never turn into another player-owned network request.
//!
//! Only progressive MP4 is served, as one validated snapshot of at most 16 MiB per route.
//! The snapshot streams into an unlinked temporary file in the origin's `tmp/` directory and
//! every range is read back from that file, so heap use does not grow with the asset.
use nativeview_http::{
    HttpClient, HttpClientConfig, HttpError, HttpMethod, HttpRedirectPolicy, HttpRequest,
    MAX_RESPONSE_BYTES, MAX_URL_BYTES, SchemePolicy, SsrfPolicy, parse_url, validate_header_value,
};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use super::{IDLE, State, mp4, quota::Quota, reject, request};

const MAX_ASSET_BYTES: u64 = MAX_RESPONSE_BYTES as u64;
const CHUNK: usize = 16 * 1024;
const FORBIDDEN: &str = "403 Forbidden";
const TOO_LARGE: &str = "413 Content Too Large";
const BAD_GATEWAY: &str = "502 Bad Gateway";
const EXHAUSTED: &str = "507 Insufficient Storage";

pub(super) enum Source {
    Url(String),
    File(File),
}

/// Policy verdicts are final. A failed or quota-limited fetch is retried by the next request.
type Fetched = Result<Arc<Snapshot>, &'static str>;

pub(super) struct Asset {
    source: Source,
    spill: Option<PathBuf>,
    snapshot: Mutex<Option<Fetched>>,
}

/// Validated bytes in an unlinked file. Its size stays reserved in the guest's quota.
struct Snapshot {
    file: File,
    len: u64,
    quota: Arc<Quota>,
}

impl Snapshot {
    fn create(spill: Option<&Path>, quota: Arc<Quota>) -> io::Result<Self> {
        let file = match spill {
            Some(dir) if std::fs::create_dir_all(dir).is_ok() => tempfile::tempfile_in(dir),
            _ => tempfile::tempfile(),
        }?;
        Ok(Self {
            file,
            len: 0,
            quota,
        })
    }

    fn fill(&mut self, source: impl Read) -> Result<(), &'static str> {
        match io::copy(&mut source.take(MAX_ASSET_BYTES + 1), self) {
            Ok(_) if self.len > MAX_ASSET_BYTES => Err(TOO_LARGE),
            Ok(_) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::StorageFull => Err(EXHAUSTED),
            Err(_) => Err(BAD_GATEWAY),
        }
    }

    fn send(&self, mut client: &TcpStream, mut offset: u64, mut remaining: u64) -> io::Result<()> {
        let mut chunk = [0u8; CHUNK];
        while remaining > 0 {
            let n = remaining.min(CHUNK as u64) as usize;
            mp4::read_exact_at(&self.file, &mut chunk[..n], offset)?;
            client.write_all(&chunk[..n])?;
            offset += n as u64;
            remaining -= n as u64;
        }
        Ok(())
    }
}

impl Write for Snapshot {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let want = buf.len() as u64;
        if !self.quota.reserve(want) {
            return Err(io::ErrorKind::StorageFull.into());
        }
        let written = (&self.file).write(buf);
        let done = written.as_ref().map_or(0, |n| *n as u64);
        self.quota.release(want - done);
        self.len += done;
        written
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        self.quota.release(self.len);
    }
}

fn http(policy: SsrfPolicy) -> HttpClient {
    HttpClient::with_config(HttpClientConfig {
        ssrf_policy: policy,
        default_redirect_policy: HttpRedirectPolicy::Manual,
        scheme_policy: if policy == SsrfPolicy::AllowLoopback {
            SchemePolicy::HttpsOrLoopbackHttp
        } else {
            SchemePolicy::HttpsOnly
        },
        pool_max_idle_per_host: 0,
        accept_compressed: false,
        read_timeout: Some(IDLE),
        ..Default::default()
    })
}

fn failure(error: HttpError) -> &'static str {
    match error {
        HttpError::SsrfBlocked { .. } | HttpError::SchemeBlocked(_) => FORBIDDEN,
        HttpError::ResponseTooLarge { .. } => TOO_LARGE,
        _ => BAD_GATEWAY,
    }
}

impl Asset {
    pub fn new(source: Source, spill: Option<PathBuf>) -> Self {
        Self {
            source,
            spill,
            snapshot: Mutex::new(None),
        }
    }

    fn fetch(&self, state: &State) -> Result<Snapshot, &'static str> {
        let mut snapshot = Snapshot::create(self.spill.as_deref(), state.quota.clone())
            .map_err(|_| BAD_GATEWAY)?;
        match &self.source {
            Source::File(file) => {
                let mut file = file;
                file.seek(SeekFrom::Start(0)).map_err(|_| BAD_GATEWAY)?;
                snapshot.fill(file)?;
            }
            Source::Url(url) => {
                if parse_url(url, MAX_URL_BYTES as usize).is_ok_and(|u| request::bad_port(u.port)) {
                    return Err(FORBIDDEN);
                }
                let mut req = HttpRequest::get(url);
                req.follow_redirects = false;
                // `fill` stops one byte past the limit and reports it as too large.
                req.max_response_bytes = MAX_RESPONSE_BYTES.saturating_add(1);
                let response = http(state.policy)
                    .open_response_stream_cancellable(&req, state.stopped.clone())
                    .map_err(failure)?;
                let head = response.head();
                if (300..400).contains(&head.status) {
                    return Err(FORBIDDEN);
                }
                if head.status != 200 {
                    return Err(BAD_GATEWAY);
                }
                if head
                    .header("Content-Length")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|n| n > MAX_ASSET_BYTES)
                {
                    return Err(TOO_LARGE);
                }
                snapshot.fill(response)?;
            }
        }
        if !mp4::self_contained(&snapshot.file, snapshot.len) {
            return Err(FORBIDDEN);
        }
        Ok(snapshot)
    }

    fn snapshot(&self, state: &State) -> Fetched {
        let mut slot = self.snapshot.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(done) = slot.as_ref() {
            return done.clone();
        }
        let fetched = self.fetch(state).map(Arc::new);
        if matches!(fetched, Ok(_) | Err(FORBIDDEN | TOO_LARGE)) {
            *slot = Some(fetched.clone());
        }
        fetched
    }

    pub fn serve(
        &self,
        state: &State,
        mut client: &TcpStream,
        request: &request::Request<'_>,
    ) -> io::Result<()> {
        if !matches!(request.method, "GET" | "HEAD") {
            return reject(client, FORBIDDEN);
        }
        let snapshot = match self.snapshot(state) {
            Ok(snapshot) => snapshot,
            Err(status) => return reject(client, status),
        };
        let size = snapshot.len;
        let (first, count) = if let Some(range) = request.range {
            let Some((first, last)) = byte_range(range, size) else {
                return write!(
                    client,
                    "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{size}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
                );
            };
            write!(
                client,
                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {first}-{last}/{size}\r\n"
            )?;
            (first, last - first + 1)
        } else {
            client.write_all(b"HTTP/1.1 200 OK\r\n")?;
            (0, size)
        };
        write!(
            client,
            "Content-Type: video/mp4\r\nAccept-Ranges: bytes\r\nContent-Length: {count}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n"
        )?;
        if request.method == "GET" {
            snapshot.send(client, first, count)?;
        }
        Ok(())
    }
}

fn byte_range(range: &str, size: u64) -> Option<(u64, u64)> {
    let (begin, end) = range.strip_prefix("bytes=")?.split_once('-')?;
    if !begin.bytes().chain(end.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let last = size.checked_sub(1)?;
    let (start, end) = if begin.is_empty() {
        (size.saturating_sub(end.parse::<u64>().ok()?), last)
    } else {
        let end = if end.is_empty() {
            last
        } else {
            end.parse::<u64>().ok()?.min(last)
        };
        (begin.parse::<u64>().ok()?, end)
    };
    (start <= end).then_some((start, end))
}

// Plain HTTP is only available to explicitly enabled local development origins.
pub(super) fn forward(
    state: &State,
    mut client: &TcpStream,
    request: &request::Request<'_>,
) -> io::Result<()> {
    let Ok(target) = parse_url(request.target, MAX_URL_BYTES as usize) else {
        return reject(client, "400 Bad Request");
    };
    if !matches!(request.method, "GET" | "HEAD")
        || target.is_https
        || !state
            .dev
            .as_ref()
            .is_some_and(|dev| dev.same_origin(&target))
        || request.host.contains(['/', '?', '#'])
        || !parse_url(&format!("http://{}", request.host), MAX_URL_BYTES as usize)
            .is_ok_and(|host| target.same_origin(&host))
    {
        return reject(client, FORBIDDEN);
    }
    let mut req = HttpRequest::get(request.target);
    req.max_response_bytes = MAX_RESPONSE_BYTES;
    if request.method == "HEAD" {
        req.method = HttpMethod::Head;
    }
    req.follow_redirects = false;
    let mut response = match http(SsrfPolicy::AllowLoopback)
        .open_response_stream_cancellable(&req, state.stopped.clone())
    {
        Ok(response) => response,
        Err(error) => return reject(client, failure(error)),
    };
    let status = response.head().status;
    if !(200..300).contains(&status) {
        return reject(client, FORBIDDEN);
    }
    write!(
        client,
        "HTTP/1.1 {status} OK\r\nConnection: close\r\nCache-Control: no-store\r\n"
    )?;
    for name in ["Content-Length", "Content-Type"] {
        if let Some(value) = response.head().header(name) {
            if validate_header_value(value).is_err()
                || (name == "Content-Length"
                    && (matches!(status, 204 | 205)
                        || value.is_empty()
                        || !value.bytes().all(|b| b.is_ascii_digit())))
            {
                continue;
            }
            write!(client, "{name}: {value}\r\n")?;
        }
    }
    client.write_all(b"\r\n")?;
    if request.method != "HEAD" && !matches!(status, 204 | 205) {
        io::copy(&mut response, &mut client)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ranges_are_ascii_and_clamp_before_narrowing() {
        for range in [
            "bytes=+0-+5",
            "bytes=-0",
            "bytes=0-1,4-5",
            "bytes=-",
            "bytes=5-3",
        ] {
            assert_eq!(byte_range(range, 8), None);
        }
        assert_eq!(byte_range("bytes=2-4294967296", 8), Some((2, 7)));
        assert_eq!(byte_range("bytes=-99", 8), Some((0, 7)));
        assert_eq!(byte_range("bytes=0-", 0), None);
    }

    #[test]
    fn snapshot_reserves_quota_and_returns_it_on_drop() {
        let quota = Arc::new(Quota::default());
        let mut snapshot = Snapshot::create(None, quota.clone()).unwrap();
        snapshot.fill(&[7u8; 1000][..]).unwrap();
        assert_eq!(quota.usage().0, 1000);
        let mut other = Snapshot::create(None, quota.clone()).unwrap();
        let huge = io::repeat(0).take(super::super::quota::MAX_SNAPSHOT_BYTES);
        assert_eq!(other.fill(huge), Err(TOO_LARGE));
        drop(other);
        assert_eq!(quota.usage().0, 1000);
        drop(snapshot);
        assert_eq!(quota.usage().0, 0);
    }
}
