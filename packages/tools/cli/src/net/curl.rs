//! Production [`HttpTransport`] backed by `curl --config -`, passing secret headers strictly on
//! stdin and streaming `RequestBody::File` via `--upload-file` (PUT) or `--data-binary @path` (POST).

use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use super::http::{RequestBody, HttpError, HttpMethod, HttpRequest, HttpResponse, HttpTransport};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Production [`HttpTransport`] invoking the system `curl` binary.
#[derive(Debug, Default, Clone, Copy)]
pub struct CurlHttpTransport {
    /// Optional default timeout applied when `request.timeout` is `None`.
    pub default_timeout: Option<Duration>,
}

impl CurlHttpTransport {
    /// Creates a [`CurlHttpTransport`] with a default transfer timeout of 120 seconds.
    #[must_use]
    pub const fn new() -> Self {
        Self { default_timeout: Some(Duration::from_secs(120)) }
    }
}

fn reject_control_chars(label: &str, value: &str) -> Result<(), HttpError> {
    if value.bytes().any(|b| b == b'\r' || b == b'\n' || b == b'\0') {
        return Err(HttpError::InvalidRequest(format!(
            "{label} must not contain CR, LF, or NUL bytes"
        )));
    }
    Ok(())
}

fn escape_curl_config_string(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('"');
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Pure builder returning `(argv, config_stdin)` for [`CurlHttpTransport`].
///
/// Guarantees that values in `request.secret_headers` NEVER appear in `argv` and are emitted only
/// inside `config_stdin` consumed by `curl --config -`.
pub fn build_curl_invocation(
    request: &HttpRequest,
    headers_dump_path: &Path,
    bytes_body_path: Option<&Path>,
    default_timeout: Option<Duration>,
) -> Result<(Vec<String>, String), HttpError> {
    reject_control_chars("URL", &request.url)?;
    if !(request.url.starts_with("https://") || request.url.starts_with("http://")) {
        return Err(HttpError::InvalidRequest(format!(
            "unsupported URL scheme in '{}' (expected http:// or https://)",
            request.url
        )));
    }
    for (k, v) in &request.headers {
        if k.trim().is_empty() {
            return Err(HttpError::InvalidRequest("header name must not be empty".to_owned()));
        }
        reject_control_chars("header name", k)?;
        reject_control_chars("header value", v)?;
    }
    for (k, v) in &request.secret_headers {
        if k.trim().is_empty() {
            return Err(HttpError::InvalidRequest(
                "secret header name must not be empty".to_owned(),
            ));
        }
        reject_control_chars("secret header name", k)?;
        reject_control_chars("secret header value", v.expose_secret())?;
    }

    let mut argv = vec![
        "-sS".to_owned(),
        "--globoff".to_owned(),
        "--proto".to_owned(),
        "=http,https".to_owned(),
        "--proto-redir".to_owned(),
        "=http,https".to_owned(),
        "--dump-header".to_owned(),
        headers_dump_path.to_string_lossy().into_owned(),
        "--config".to_owned(),
        "-".to_owned(),
    ];

    if request.follow_redirects {
        argv.push("--location".to_owned());
    }
    if let Some(timeout) = request.timeout.or(default_timeout) {
        let secs = timeout.as_secs().max(1);
        argv.push("--max-time".to_owned());
        argv.push(secs.to_string());
    }

    let body_path: Option<&Path> = match &request.body {
        RequestBody::Empty => None,
        RequestBody::Bytes(_) => {
            let p = bytes_body_path.ok_or_else(|| {
                HttpError::InvalidRequest("missing temp file path for RequestBody::Bytes".to_owned())
            })?;
            Some(p)
        }
        RequestBody::File(p) => Some(p.as_path()),
    };

    match (request.method, body_path) {
        (HttpMethod::Head, _) => {
            argv.push("--head".to_owned());
        }
        (HttpMethod::Put, Some(path)) => {
            argv.push("--upload-file".to_owned());
            argv.push(path.to_string_lossy().into_owned());
        }
        (method, Some(path)) => {
            argv.push("--request".to_owned());
            argv.push(method.as_str().to_owned());
            argv.push("--data-binary".to_owned());
            argv.push(format!("@{}", path.to_string_lossy()));
        }
        (method, None) => {
            argv.push("--request".to_owned());
            argv.push(method.as_str().to_owned());
        }
    }

    for (k, v) in &request.headers {
        argv.push("-H".to_owned());
        argv.push(format!("{k}: {v}"));
    }

    let mut config = String::new();
    for (k, secret) in &request.secret_headers {
        let header_line = format!("{k}: {}", secret.expose_secret());
        config.push_str("header = ");
        config.push_str(&escape_curl_config_string(&header_line));
        config.push('\n');
    }
    config.push_str("url = ");
    config.push_str(&escape_curl_config_string(&request.url));
    config.push('\n');

    Ok((argv, config))
}

/// Parses a `curl --dump-header` output buffer (handling `100 Continue` and redirect chains by
/// inspecting the final HTTP status block).
pub fn parse_curl_header_dump(raw: &[u8]) -> Result<(u16, Vec<(String, String)>), HttpError> {
    let text = String::from_utf8_lossy(raw);
    let mut final_block: Option<(u16, Vec<(String, String)>)> = None;
    let mut current_status: Option<u16> = None;
    let mut current_headers: Vec<(String, String)> = Vec::new();

    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.starts_with("HTTP/") {
            if let Some(status) = current_status.take() {
                final_block = Some((status, std::mem::take(&mut current_headers)));
            }
            let status_token = line.split_whitespace().nth(1).ok_or_else(|| {
                HttpError::ResponseParse(format!("malformed HTTP status line: '{line}'"))
            })?;
            let code = status_token.parse::<u16>().map_err(|_| {
                HttpError::ResponseParse(format!("invalid HTTP status code: '{status_token}'"))
            })?;
            current_status = Some(code);
        } else if line.is_empty() {
            if let Some(status) = current_status.take() {
                final_block = Some((status, std::mem::take(&mut current_headers)));
            }
        } else if current_status.is_some()
            && let Some((name, val)) = line.split_once(':')
        {
            current_headers.push((name.trim().to_owned(), val.trim().to_owned()));
        }
    }

    if let Some(status) = current_status {
        final_block = Some((status, current_headers));
    }

    final_block.ok_or_else(|| {
        HttpError::ResponseParse("curl header dump did not contain an HTTP status line".to_owned())
    })
}

struct TempFileGuard(PathBuf);

impl TempFileGuard {
    fn create(prefix: &str, bytes: &[u8]) -> Result<Self, HttpError> {
        let pid = std::process::id();
        let dir = env::temp_dir();
        for _ in 0..64 {
            let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = dir.join(format!("nv-{prefix}-{pid}-{seq}.tmp"));
            let mut opts = OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            match opts.open(&path) {
                Ok(mut file) => {
                    if !bytes.is_empty() {
                        file.write_all(bytes).map_err(|e| {
                            let _ = fs::remove_file(&path);
                            HttpError::Io(format!("failed to write temp file: {e}"))
                        })?;
                    }
                    return Ok(Self(path));
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    return Err(HttpError::Io(format!(
                        "failed to create temp file '{}': {e}",
                        path.display()
                    )));
                }
            }
        }
        Err(HttpError::Io("exhausted attempts creating unique temp file".to_owned()))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub(crate) fn write_stdin_and_wait(
    mut child: std::process::Child,
    input: &[u8],
) -> Result<std::process::Output, HttpError> {
    let mut stdin_err: Option<std::io::Error> = None;
    if let Some(mut stdin) = child.stdin.take()
        && let Err(e) = stdin.write_all(input)
        && e.kind() != std::io::ErrorKind::BrokenPipe
    {
        stdin_err = Some(e);
    }

    let output = child
        .wait_with_output()
        .map_err(|e| HttpError::Io(format!("failed waiting for `curl`: {e}")))?;

    if output.status.success()
        && let Some(e) = stdin_err
    {
        return Err(HttpError::Io(format!(
            "failed to write `curl --config -` stdin: {e}"
        )));
    }
    Ok(output)
}

impl HttpTransport for CurlHttpTransport {
    fn send(&mut self, request: &HttpRequest) -> Result<HttpResponse, HttpError> {
        if let RequestBody::File(ref path) = request.body
            && !path.is_file()
        {
            return Err(HttpError::InvalidRequest(format!(
                "upload body file does not exist: '{}'",
                path.display()
            )));
        }

        let headers_tmp = TempFileGuard::create("curl-hdrs", &[])?;
        let body_tmp = match &request.body {
            RequestBody::Bytes(bytes) => Some(TempFileGuard::create("curl-body", bytes)?),
            RequestBody::Empty | RequestBody::File(_) => None,
        };

        let (argv, config_stdin) = build_curl_invocation(
            request,
            headers_tmp.path(),
            body_tmp.as_ref().map(TempFileGuard::path),
            self.default_timeout,
        )?;

        let child = Command::new("curl")
            .args(&argv)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| HttpError::Io(format!("failed to spawn `curl`: {e}")))?;

        let output = write_stdin_and_wait(child, config_stdin.as_bytes())?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            return Err(HttpError::CurlFailed { exit_code: output.status.code(), stderr });
        }

        let raw_headers = fs::read(headers_tmp.path())
            .map_err(|e| HttpError::Io(format!("failed to read curl header dump: {e}")))?;
        let (status, headers) = parse_curl_header_dump(&raw_headers)?;
        let body = if request.method == HttpMethod::Head { Vec::new() } else { output.stdout };
        Ok(HttpResponse { status, headers, body })
    }
}
