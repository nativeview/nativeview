//! Mode A detached DevTools transport proxy (`nv debug proxy`) and window launcher (`nv debug ui`).
//!
//! `nv debug proxy` reads length-prefixed `[u32_le len][NV_DEVTOOLS request bytes]` frames from
//! stdin, forwards each request through `nv dev`'s control socket (which adds the source text to
//! places), and writes `[u32_le len][NV_DEVTOOLS response bytes]` frames to stdout.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use nativeview_engine::devtools::{DevToolsRequest, DevToolsResponse};

use crate::dev::control::ControlRequest;
use crate::dev::session::DevSessionInfo;
use crate::dev::wait::send_control_request;

use super::DebugOptions;

/// Maximum binary frame length accepted on the stdio proxy pipe (`16 MiB`).
pub(crate) const MAX_PROXY_FRAME_BYTES: usize = 16 * 1024 * 1024;

/// Reads one length-prefixed binary frame (`[u32_le len][payload]`). Returns `Ok(None)` on clean EOF.
pub(crate) fn read_frame<R: Read>(reader: &mut R) -> io::Result<Option<Vec<u8>>> {
    let mut len_buf = [0u8; 4];
    match reader.read_exact(&mut len_buf) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_PROXY_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid proxy frame length {len}"),
        ));
    }
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload)?;
    Ok(Some(payload))
}

/// Writes one length-prefixed binary frame (`[u32_le len][payload]`) and flushes.
pub(crate) fn write_frame<W: Write>(writer: &mut W, payload: &[u8]) -> io::Result<()> {
    let len = u32::try_from(payload.len()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "proxy frame exceeds u32::MAX bytes",
        )
    })?;
    writer.write_all(&len.to_le_bytes())?;
    writer.write_all(payload)?;
    writer.flush()
}

/// Runs the persistent binary stdio bridge forwarding `NV_DEVTOOLS` frames to `session`.
pub(crate) fn run_debug_proxy(
    session: &DevSessionInfo,
    host_id: Option<&str>,
    timeout_ms: u64,
) -> Result<(), String> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = io::BufReader::new(stdin.lock());
    let mut writer = io::BufWriter::new(stdout.lock());

    while let Some(raw_req) =
        read_frame(&mut reader).map_err(|e| format!("proxy stdin read failed: {e}"))?
    {
        let resp = match DevToolsRequest::from_bytes(&raw_req) {
            Ok(request) => {
                let req_timeout_ms =
                    crate::source::effective_request_timeout_ms(&request, timeout_ms);
                let ctrl_timeout = Duration::from_millis(req_timeout_ms.saturating_add(1_000));
                match send_control_request(
                    session,
                    &ControlRequest::Debug {
                        host_id: host_id.map(str::to_owned),
                        request,
                        timeout_ms: req_timeout_ms,
                    },
                    ctrl_timeout,
                ) {
                    Ok(ctrl) => ctrl.debug_response.unwrap_or_else(|| DevToolsResponse::Error {
                        code: if ctrl.status == "timeout" { 504 } else { 502 },
                        message: ctrl.error.unwrap_or_else(|| {
                            format!("dev daemon returned status `{}`", ctrl.status)
                        }),
                    }),
                    Err(err) => DevToolsResponse::Error {
                        code: 503,
                        message: err,
                    },
                }
            }
            Err(err) => DevToolsResponse::Error {
                code: 400,
                message: format!("invalid NV_DEVTOOLS request: {err}"),
            },
        };

        let raw_resp = resp.to_bytes().unwrap_or_else(|_| {
            DevToolsResponse::Error {
                code: 500,
                message: "failed to encode NV_DEVTOOLS response".to_owned(),
            }
            .to_bytes()
            .unwrap_or_default()
        });
        write_frame(&mut writer, &raw_resp)
            .map_err(|e| format!("proxy stdout write failed: {e}"))?;
    }
    Ok(())
}

/// Spawns the detached Mode A `nv-devtools` desktop window targeting either a direct WebSocket
/// endpoint (`ws_url`) or the running `nv dev` session via `nv debug proxy`.
pub(crate) fn run_debug_ui(
    opts: &DebugOptions,
    repo_root: &Path,
    target_dir: &Path,
    ws_url: Option<&str>,
    width: f32,
    height: f32,
) -> Result<(), String> {
    let nv_exe = std::env::current_exe()
        .map_err(|e| format!("failed to locate current `nv` executable: {e}"))?;

    let mut ui_args: Vec<String> = vec![
        "--timeout-ms".to_owned(),
        opts.timeout_ms.to_string(),
        "--width".to_owned(),
        format!("{width:.0}"),
        "--height".to_owned(),
        format!("{height:.0}"),
    ];
    if let Some(ws) = ws_url {
        ui_args.push("--ws".to_owned());
        ui_args.push(ws.to_owned());
    } else {
        ui_args.push("--nv-bin".to_owned());
        ui_args.push(nv_exe.display().to_string());
    }
    if let Some(ref host) = opts.host {
        ui_args.push("--host".to_owned());
        ui_args.push(host.clone());
    }
    if let Some(ref pkg) = opts.package {
        ui_args.push("--package".to_owned());
        ui_args.push(pkg.clone());
    }
    if let Some(ref app_path) = opts.app_path {
        ui_args.push("--app-path".to_owned());
        ui_args.push(app_path.display().to_string());
    }

    let status = if let Some(bin) = find_devtools_binary(&nv_exe, target_dir) {
        Command::new(bin)
            .args(&ui_args)
            .stdin(Stdio::null())
            .status()
            .map_err(|e| format!("failed to launch `nv-devtools`: {e}"))?
    } else {
        Command::new("cargo")
            .current_dir(repo_root)
            .args([
                "run",
                "-p",
                "nativeview-devtools",
                "--features",
                "skia",
                "--bin",
                "nv-devtools",
                "--",
            ])
            .args(&ui_args)
            .stdin(Stdio::null())
            .status()
            .map_err(|e| format!("failed to launch `cargo run -p nativeview-devtools`: {e}"))?
    };

    if status.success() {
        Ok(())
    } else {
        Err(format!("`nv-devtools` exited with status {status}"))
    }
}

fn find_devtools_binary(nv_exe: &Path, target_dir: &Path) -> Option<PathBuf> {
    let bin_name = if cfg!(windows) {
        "nv-devtools.exe"
    } else {
        "nv-devtools"
    };
    let candidates = [
        nv_exe.parent().map(|p| p.join(bin_name)),
        Some(target_dir.join("debug").join(bin_name)),
        Some(target_dir.join("release").join(bin_name)),
    ];
    candidates
        .into_iter()
        .flatten()
        .find(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn proxy_frame_roundtrips_binary_devtools_request_and_eof() {
        let req = DevToolsRequest::GetTree {
            root: None,
            max_depth: 4,
        };
        let bytes = req.to_bytes().expect("encode request");
        let mut wire = Vec::new();
        write_frame(&mut wire, &bytes).expect("write frame");

        let mut cursor = Cursor::new(wire);
        let first = read_frame(&mut cursor)
            .expect("read frame")
            .expect("expected payload");
        let decoded = DevToolsRequest::from_bytes(&first).expect("decode request");
        assert_eq!(decoded, req);
        assert!(read_frame(&mut cursor).expect("eof read").is_none());
    }
}
