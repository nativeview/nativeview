//! Standalone Mode A detached Elements & Styles DevTools desktop window (`nv-devtools`).
//!
//! Spawns `nv debug proxy` as a child process and exchanges binary `NV_DEVTOOLS` frames over
//! length-prefixed stdin/stdout, keeping zero JSON or `nv dev` daemon coupling inside
//! `nativeview-devtools`.

use std::cell::RefCell;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::rc::Rc;
use std::time::Duration;

use nativeview_devtools::{
    DevToolsCallbacks, SharedTransport, SharedWsTransport, async_source_callback,
    run_detached_devtools_window_with_callbacks,
};
use nativeview_engine::devtools::{
    DevToolsRequest, DevToolsResponse, DevToolsTransport, SourceRequest,
};

const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone)]
struct CliArgs {
    ws_url: Option<String>,
    nv_bin: String,
    host: Option<String>,
    package: Option<String>,
    app_path: Option<String>,
    timeout_ms: u64,
    title: String,
    width: f32,
    height: f32,
}

impl Default for CliArgs {
    fn default() -> Self {
        Self {
            ws_url: None,
            nv_bin: "nv".to_owned(),
            host: None,
            package: None,
            app_path: None,
            timeout_ms: 5_000,
            title: "NativeView DevTools".to_owned(),
            width: 1120.0,
            height: 740.0,
        }
    }
}

fn parse_args() -> Result<CliArgs, String> {
    let mut cfg = CliArgs::default();
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--ws" => cfg.ws_url = Some(it.next().ok_or("--ws requires a ws:// URL")?),
            "--nv-bin" => cfg.nv_bin = it.next().ok_or("--nv-bin requires a path")?,
            "--host" => cfg.host = Some(it.next().ok_or("--host requires a value")?),
            "-p" | "--package" => {
                cfg.package = Some(it.next().ok_or("--package requires a value")?)
            }
            "--app-path" => cfg.app_path = Some(it.next().ok_or("--app-path requires a path")?),
            "--timeout-ms" => {
                let raw = it.next().ok_or("--timeout-ms requires a number")?;
                cfg.timeout_ms = raw
                    .parse()
                    .map_err(|e| format!("invalid --timeout-ms `{raw}`: {e}"))?;
            }
            "--title" => cfg.title = it.next().ok_or("--title requires a value")?,
            "--width" => {
                let raw = it.next().ok_or("--width requires a number")?;
                cfg.width = raw
                    .parse()
                    .map_err(|e| format!("invalid --width `{raw}`: {e}"))?;
            }
            "--height" => {
                let raw = it.next().ok_or("--height requires a number")?;
                cfg.height = raw
                    .parse()
                    .map_err(|e| format!("invalid --height `{raw}`: {e}"))?;
            }
            "-h" | "--help" => {
                println!(
                    "Usage: nv-devtools [--ws <ws://host:port>] [--nv-bin <path>] [--host <id>] [-p <pkg>] [--app-path <dir>] [--timeout-ms <ms>] [--width <px>] [--height <px>]"
                );
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    if !cfg.width.is_finite() || cfg.width < 100.0 || !cfg.height.is_finite() || cfg.height < 100.0
    {
        return Err("invalid --width/--height (must be finite and >= 100)".to_owned());
    }
    if cfg.ws_url.is_some() && cfg.host.is_some() {
        return Err(
            "--host cannot be combined with --ws; omit --ws to target a host via `nv dev`"
                .to_owned(),
        );
    }
    Ok(cfg)
}

struct StdioProxyTransport {
    child: Child,
    stdin: BufWriter<ChildStdin>,
    stdout: BufReader<ChildStdout>,
}

impl StdioProxyTransport {
    fn spawn(cfg: &CliArgs) -> io::Result<Self> {
        let mut cmd = Command::new(&cfg.nv_bin);
        cmd.arg("debug");
        if let Some(ref host) = cfg.host {
            cmd.args(["--host", host]);
        }
        if let Some(ref pkg) = cfg.package {
            cmd.args(["--package", pkg]);
        }
        if let Some(ref app_path) = cfg.app_path {
            cmd.args(["--app-path", app_path]);
        }
        cmd.args(["--timeout-ms", &cfg.timeout_ms.to_string(), "proxy"]);
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());

        let mut child = cmd.spawn()?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("missing child stdin"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("missing child stdout"))?;
        Ok(Self {
            child,
            stdin: BufWriter::new(stdin),
            stdout: BufReader::new(stdout),
        })
    }

    fn roundtrip_bytes(&mut self, payload: &[u8]) -> io::Result<Vec<u8>> {
        let len = u32::try_from(payload.len())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "frame too large"))?;
        self.stdin.write_all(&len.to_le_bytes())?;
        self.stdin.write_all(payload)?;
        self.stdin.flush()?;

        let mut resp_len_buf = [0u8; 4];
        self.stdout.read_exact(&mut resp_len_buf)?;
        let resp_len = u32::from_le_bytes(resp_len_buf) as usize;
        if resp_len == 0 || resp_len > MAX_FRAME_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("invalid proxy response frame length {resp_len}"),
            ));
        }
        let mut resp_buf = vec![0u8; resp_len];
        self.stdout.read_exact(&mut resp_buf)?;
        Ok(resp_buf)
    }
}

impl DevToolsTransport for StdioProxyTransport {
    fn send(&mut self, request: &DevToolsRequest) -> DevToolsResponse {
        let raw_req = match request.to_bytes() {
            Ok(b) => b,
            Err(e) => {
                return DevToolsResponse::Error {
                    code: 400,
                    message: format!("encode request failed: {e}"),
                };
            }
        };
        match self.roundtrip_bytes(&raw_req) {
            Ok(raw_resp) => DevToolsResponse::from_bytes(&raw_resp).unwrap_or_else(|e| {
                DevToolsResponse::Error {
                    code: 500,
                    message: format!("decode response failed: {e}"),
                }
            }),
            Err(e) => DevToolsResponse::Error {
                code: 503,
                message: format!("devtools proxy disconnected: {e}"),
            },
        }
    }
}

impl Drop for StdioProxyTransport {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn main() {
    let cfg = match parse_args() {
        Ok(c) => c,
        Err(err) => {
            eprintln!("error: {err}");
            std::process::exit(2);
        }
    };

    if let Some(ref ws_url) = cfg.ws_url {
        let ws = match SharedWsTransport::connect(ws_url, Duration::from_millis(cfg.timeout_ms)) {
            Ok(w) => w,
            Err(err) => {
                eprintln!("error: failed to connect to `{ws_url}`: {err}");
                std::process::exit(1);
            }
        };
        let callbacks = DevToolsCallbacks {
            on_reconnect: Some(ws.reconnect_callback()),
            initial_remote: Some(ws.connection_info()),
            has_dev_status_channel: true,
            poll_dev_statuses: Some(ws.dev_status_poller()),
            ..DevToolsCallbacks::default()
        };
        let transport: SharedTransport = ws.into_shared_transport();
        if let Err(err) = run_detached_devtools_window_with_callbacks(
            transport, cfg.title, cfg.width, cfg.height, callbacks,
        ) {
            eprintln!("error: DevTools window failed: {err}");
            std::process::exit(1);
        }
        return;
    }

    let transport_impl = match StdioProxyTransport::spawn(&cfg) {
        Ok(t) => t,
        Err(err) => {
            eprintln!("error: failed to spawn `{}` debug proxy: {err}", cfg.nv_bin);
            std::process::exit(1);
        }
    };
    let transport: SharedTransport = Rc::new(RefCell::new(transport_impl));
    // Run `SourceRequest` RPCs (including 120s Tier-2 `AddVariant` builds) on a dedicated
    // background worker + proxy process so the detached DevTools UI thread never freezes and
    // `"Building variant..."` paints immediately.
    let bg_cfg = cfg.clone();
    let mut bg_proxy: Option<StdioProxyTransport> = None;
    let source_cb = async_source_callback(move |req: SourceRequest| {
        if bg_proxy.is_none() {
            match StdioProxyTransport::spawn(&bg_cfg) {
                Ok(p) => bg_proxy = Some(p),
                Err(err) => {
                    return DevToolsResponse::Error {
                        code: 503,
                        message: format!("failed to spawn source proxy: {err}"),
                    };
                }
            }
        }
        let resp = match bg_proxy.as_mut() {
            Some(proxy) => proxy.send(&DevToolsRequest::Source(req)),
            None => DevToolsResponse::Error {
                code: 503,
                message: "source proxy unavailable".to_owned(),
            },
        };
        if matches!(resp, DevToolsResponse::Error { code: 503, .. }) {
            bg_proxy = None;
        }
        resp
    });
    let callbacks = DevToolsCallbacks {
        source: Some(source_cb),
        ..DevToolsCallbacks::default()
    };
    if let Err(err) = run_detached_devtools_window_with_callbacks(
        transport, cfg.title, cfg.width, cfg.height, callbacks,
    ) {
        eprintln!("error: DevTools window failed: {err}");
        std::process::exit(1);
    }
}
