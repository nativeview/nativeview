//! CLI argument parser for `nativeview-tui-shell`, mirroring `hosts/skia-shell` flags where
//! meaningful for terminal hosting.

use std::path::PathBuf;

pub(crate) const DEFAULT_WS_URL: &str = "ws://127.0.0.1:8089";
pub(crate) const DEFAULT_COLS: u16 = 80;
pub(crate) const DEFAULT_ROWS: u16 = 24;

pub(crate) const USAGE: &str = "\
Usage:
  nativeview-tui-shell [--demo] [OPTIONS]
  nativeview-tui-shell <dylib_path> [OPTIONS]

Options:
  --demo                 Run the built-in interactive NodeStore + nativeview-ui TUI demo
  --dylib <path>         Path to a compiled NV app cdylib (alternative to positional arg)
  --ws <url>             Connect to nv dev WebSocket hot-reload server (client_kind \"tui\")
  --no-ws                Disable WebSocket hot-reload client
  --width <cols>         Headless terminal width in cells (default: 80)
  --height <rows>        Headless terminal height in cells (default: 24)
  --screenshot <path>    Render headlessly to a UTF-8 cell-grid text file (`-` for stdout) and exit
  -h, --help             Show this help message";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LaunchTarget {
    Demo,
    Dylib(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CliConfig {
    pub(crate) target: LaunchTarget,
    pub(crate) ws_url: Option<String>,
    pub(crate) width: u16,
    pub(crate) height: u16,
    pub(crate) screenshot_path: Option<PathBuf>,
}

fn parse_pos_u16<I: Iterator<Item = String>>(iter: &mut I, flag: &str) -> Result<u16, String> {
    let raw = iter
        .next()
        .ok_or_else(|| format!("{flag} requires a positive integer argument"))?;
    let val: u16 = raw
        .parse()
        .map_err(|_| format!("invalid {flag} value '{raw}' (expected 1..=65535)"))?;
    if val == 0 {
        return Err(format!("{flag} must be >= 1"));
    }
    Ok(val)
}

pub(crate) fn parse_args<I>(args: I) -> Result<Option<CliConfig>, String>
where
    I: IntoIterator<Item = String>,
{
    let mut iter = args.into_iter();
    let mut dylib: Option<PathBuf> = None;
    let mut ws_url: Option<String> = None;
    let mut disable_ws = false;
    let mut width = DEFAULT_COLS;
    let mut height = DEFAULT_ROWS;
    let mut screenshot_path: Option<PathBuf> = None;

    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "--demo" => dylib = None,
            "--dylib" => {
                dylib = Some(PathBuf::from(
                    iter.next().ok_or("--dylib requires a path argument")?,
                ));
            }
            "--ws" => {
                ws_url = Some(
                    iter.next()
                        .ok_or("--ws requires a WebSocket URL argument")?,
                );
                disable_ws = false;
            }
            "--no-ws" => {
                ws_url = None;
                disable_ws = true;
            }
            "--width" => width = parse_pos_u16(&mut iter, "--width")?,
            "--height" => height = parse_pos_u16(&mut iter, "--height")?,
            "--screenshot" => {
                screenshot_path = Some(PathBuf::from(
                    iter.next()
                        .ok_or("--screenshot requires an output file path or `-`")?,
                ));
            }
            other if !other.starts_with('-') => {
                if dylib.is_none() {
                    dylib = Some(PathBuf::from(other));
                } else {
                    return Err(format!("unexpected argument: '{other}'"));
                }
            }
            other => return Err(format!("unknown argument: '{other}'")),
        }
    }

    let target = if let Some(path) = dylib {
        if !disable_ws && ws_url.is_none() && screenshot_path.is_none() {
            ws_url = Some(DEFAULT_WS_URL.to_owned());
        }
        LaunchTarget::Dylib(path)
    } else {
        LaunchTarget::Demo
    };

    Ok(Some(CliConfig {
        target,
        ws_url,
        width,
        height,
        screenshot_path,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_demo_screenshot_and_dylib_flags() {
        let cfg = parse_args([
            "--demo".into(),
            "--width".into(),
            "64".into(),
            "--height".into(),
            "20".into(),
            "--screenshot".into(),
            "out.txt".into(),
        ])
        .expect("parse")
        .expect("some");
        assert_eq!(cfg.target, LaunchTarget::Demo);
        assert_eq!(cfg.width, 64);
        assert_eq!(cfg.height, 20);
        assert_eq!(cfg.screenshot_path, Some(PathBuf::from("out.txt")));
        assert_eq!(cfg.ws_url, None);

        let dylib_cfg = parse_args([
            "--dylib".into(),
            "/tmp/app.dylib".into(),
            "--ws".into(),
            "ws://127.0.0.1:9000".into(),
        ])
        .expect("parse")
        .expect("some");
        assert_eq!(dylib_cfg.target, LaunchTarget::Dylib(PathBuf::from("/tmp/app.dylib")));
        assert_eq!(dylib_cfg.ws_url.as_deref(), Some("ws://127.0.0.1:9000"));
    }
}
