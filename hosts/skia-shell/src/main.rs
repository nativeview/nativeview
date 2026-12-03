//! Native View Engine — Skia Desktop Shell CLI (`nve-skia-shell`).
//!
//! Launches any compiled NVE `cdylib` (`nve_get_interface`) inside a live cross-platform
//! `winit` window (direct Metal/Vulkan/D3D12 GPU swapchain when enabled, or Skia CPU raster blitted via `softbuffer`),
//! or renders a headless PPM screenshot with optional Frame-0 `frame0.nve2` replay & save.
//!
//! Usage:
//!   cargo run -p nve-skia-shell -- \
//!     target/debug/libnve_example_kitchen_sink.dylib \
//!     [--ws ws://127.0.0.1:8089 | --no-ws] \
//!     [--frame0 <path.nve2>] \
//!     [--screenshot <out.ppm>] [--width W] [--height H] [--scale S] [--no-hud]

mod host_services;
mod macos_bundle;
mod window;

use std::path::PathBuf;

use macos_bundle::{BundleDefaults, detect_macos_bundle, parse_presence_str};
use nve_backend_skia::gpu::GpuBackendKind;
use nve_wire::NveWireTransportKind;
use window::{
    render_headless_screenshot, render_paired_headless_screenshot,
    run_desktop_preview_with_options, run_paired_desktop_preview, DesktopPreviewOptions,
    LayoutEngineChoice, PairConnectConfig, DEFAULT_WS_URL,
};

#[derive(Debug, PartialEq)]
enum LaunchTarget {
    LocalDylib(PathBuf),
    Pair(PairConnectConfig),
}

#[derive(Debug, PartialEq)]
struct CliConfig {
    target: LaunchTarget,
    options: DesktopPreviewOptions,
    screenshot_path: Option<PathBuf>,
}

const USAGE: &str = "\
Usage:
  nve-skia-shell <dylib_path> [OPTIONS]
  nve-skia-shell --pair-connect <host:port> --pair-token <token> [--pair-transport <udp|tcp|ws>] [OPTIONS]

Options:
  --dylib <path>            Path to the compiled NVE app cdylib (alternative to positional arg)
  --pair-connect <addr>     Connect as a thin client to a live `nve pair` host (host:port or ws://.../ws/nvd)
  --pair-token <token>      Pairing token printed by `nve pair` (required with --pair-connect)
  --pair-transport <mode>   Live pairing transport: udp, tcp, or ws (default: ws, or inferred from URL scheme)
  --ws <url>                Connect to nve dev WebSocket hot-reload server (default: ws://127.0.0.1:8089)
  --no-ws                   Disable WebSocket hot-reload client
  --frame0 <path.nve2>      Pre-warm Frame-0 NVE2 keyframe before dylib load & atomically refresh on exit
  --screenshot <out.png|ppm> Render headlessly to a PNG or P6 PPM file and exit (no window opened)
  --width <px>              Logical window/viewport width (default: 420)
  --height <px>             Logical window/viewport height (default: 780)
  --scale <factor>          HiDPI scale factor for headless rendering (default: 1.0)
  --backend <mode>          Render backend: auto, metal, vulkan, d3d, or cpu (default: auto)
  --layout <taffy|yoga>     Layout engine (default: taffy; yoga requires `--features yoga`)
  --presence <mode>         App presence: standard, accessory, or adaptive (default: standard)
  --inspector               Start with the live Visual Layout & Recomposition Inspector enabled
  --no-hud                  Hide the top-left hot-reload HUD banner
  -h, --help                Show this help message";

fn parse_backend_arg(raw: &str) -> Result<GpuBackendKind, String> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("auto") {
        Ok(GpuBackendKind::platform_preferred())
    } else if s.eq_ignore_ascii_case("metal") {
        Ok(GpuBackendKind::Metal)
    } else if s.eq_ignore_ascii_case("vulkan") {
        Ok(GpuBackendKind::Vulkan)
    } else if s.eq_ignore_ascii_case("d3d") || s.eq_ignore_ascii_case("d3d12") {
        Ok(GpuBackendKind::Direct3D12)
    } else if s.eq_ignore_ascii_case("cpu")
        || s.eq_ignore_ascii_case("cpu-raster")
        || s.eq_ignore_ascii_case("softbuffer")
    {
        Ok(GpuBackendKind::CpuRaster)
    } else {
        Err(format!(
            "invalid --backend '{s}' (expected one of: auto, metal, vulkan, d3d, cpu)"
        ))
    }
}

fn infer_transport_from_addr(addr: &str) -> Option<NveWireTransportKind> {
    let trimmed = addr.trim();
    let has_prefix = |p: &str| {
        trimmed.len() >= p.len()
            && trimmed.as_bytes()[..p.len()].eq_ignore_ascii_case(p.as_bytes())
    };
    if has_prefix("quic://") || has_prefix("udp://") {
        Some(NveWireTransportKind::Quic)
    } else if has_prefix("https://") || has_prefix("wt://") {
        Some(NveWireTransportKind::WebTransport)
    } else if has_prefix("wss://") {
        Some(NveWireTransportKind::Wss)
    } else if has_prefix("ws://") || has_prefix("tcp://") {
        Some(NveWireTransportKind::Ws)
    } else {
        None
    }
}

fn parse_pos_f32(iter: &mut impl Iterator<Item = String>, flag: &str) -> Result<f32, String> {
    let raw = iter.next().ok_or_else(|| format!("{flag} requires a positive number"))?;
    let val = raw.parse::<f32>().map_err(|_| format!("invalid {flag} value: '{raw}'"))?;
    if !val.is_finite() || val <= 0.0 { return Err(format!("{flag} must be positive, got '{raw}'")); }
    Ok(val)
}

fn parse_args_with_bundle<I>(args: I, bundle: Option<BundleDefaults>) -> Result<Option<CliConfig>, String>
where
    I: IntoIterator<Item = String>,
{
    let mut iter = args.into_iter();
    let (mut dylib_path, mut pair_connect, mut pair_token, mut pair_transport) = (None, None, None, None);
    let (mut explicit_ws, mut explicit_w, mut explicit_h, mut explicit_pres) =
        (false, false, false, false);
    let mut options = DesktopPreviewOptions { ws_url: Some(DEFAULT_WS_URL.to_string()), ..Default::default() };
    let mut screenshot_path: Option<PathBuf> = None;

    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            arg if arg.starts_with("-psn_") => {}
            "--dylib" => dylib_path = Some(PathBuf::from(iter.next().ok_or("--dylib requires a path argument")?)),
            "--pair-connect" => pair_connect = Some(iter.next().ok_or("--pair-connect requires a host:port or URL argument")?),
            "--pair-token" => pair_token = Some(iter.next().ok_or("--pair-token requires a pairing token argument")?),
            "--pair-transport" => {
                let raw = iter.next().ok_or("--pair-transport requires one of: udp, tcp, ws")?;
                pair_transport = Some(NveWireTransportKind::parse(&raw).map_err(|_| {
                    format!("invalid --pair-transport '{}' (expected one of: auto, quic, webtransport, wss, ws)", raw.trim())
                })?);
            }
            "--ws" => {
                options.ws_url = Some(iter.next().ok_or("--ws requires a WebSocket URL argument")?);
                explicit_ws = true;
            }
            "--no-ws" => { options.ws_url = None; explicit_ws = true; }
            "--frame0" => options.frame0_path = Some(PathBuf::from(iter.next().ok_or("--frame0 requires a file path argument")?)),
            "--screenshot" => screenshot_path = Some(PathBuf::from(iter.next().ok_or("--screenshot requires an output PNG or PPM path")?)),
            "--width" => { options.width = parse_pos_f32(&mut iter, "--width")?; explicit_w = true; }
            "--height" => { options.height = parse_pos_f32(&mut iter, "--height")?; explicit_h = true; }
            "--scale" => options.scale_factor = parse_pos_f32(&mut iter, "--scale")?,
            "--backend" => options.preferred_backend = parse_backend_arg(&iter.next().ok_or("--backend requires one of: auto, metal, vulkan, d3d, cpu")?)?,
            "--layout" => options.layout_engine = LayoutEngineChoice::parse(&iter.next().ok_or("--layout requires one of: taffy, yoga")?)?,
            "--presence" => {
                options.presence = parse_presence_str(&iter.next().ok_or("--presence requires one of: standard, accessory, adaptive")?)?;
                explicit_pres = true;
            }
            arg if arg.starts_with("--presence=") => {
                options.presence = parse_presence_str(&arg["--presence=".len()..])?;
                explicit_pres = true;
            }
            "--inspector" => options.inspector = true,
            "--no-hud" => options.show_hud = false,
            other if !other.starts_with('-') && dylib_path.is_none() => dylib_path = Some(PathBuf::from(other)),
            other => return Err(format!("unknown argument: '{other}'")),
        }
    }

    if let Some(b) = bundle {
        if !explicit_ws { options.ws_url = None; }
        if options.ws_url.is_none() { options.show_hud = false; }
        if !explicit_pres && let Some(p) = b.presence { options.presence = p; }
        if !explicit_w && let Some(w) = b.width { options.width = w; }
        if !explicit_h && let Some(h) = b.height { options.height = h; }
        if let Some(t) = b.title { options.title = t; }
        if pair_connect.is_none() && dylib_path.is_none() { dylib_path = b.dylib_path; }
    }

    let target = if let Some(addr) = pair_connect {
        let token = pair_token
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .ok_or_else(|| "--pair-token is required when using --pair-connect".to_string())?;
        let transport = pair_transport
            .or_else(|| infer_transport_from_addr(&addr))
            .unwrap_or(NveWireTransportKind::Auto);
        if !explicit_ws {
            options.ws_url = None;
        }
        LaunchTarget::Pair(PairConnectConfig::new(addr, token, transport))
    } else if let Some(dylib_path) = dylib_path {
        LaunchTarget::LocalDylib(dylib_path)
    } else {
        return Err("missing <dylib_path> or --pair-connect <host:port> argument".to_string());
    };

    Ok(Some(CliConfig {
        target,
        options,
        screenshot_path,
    }))
}

#[cfg(test)]
fn parse_args<I>(args: I) -> Result<Option<CliConfig>, String>
where
    I: IntoIterator<Item = String>,
{
    parse_args_with_bundle(args, None)
}

fn main() {
    let config = match parse_args_with_bundle(std::env::args().skip(1), detect_macos_bundle()) {
        Ok(Some(cfg)) => cfg,
        Ok(None) => {
            println!("{USAGE}");
            return;
        }
        Err(err) => {
            eprintln!("error: {err}\n\n{USAGE}");
            std::process::exit(2);
        }
    };

    let result = match (config.target, config.screenshot_path) {
        (LaunchTarget::LocalDylib(dylib_path), Some(screenshot_path)) => {
            render_headless_screenshot(dylib_path, config.options, screenshot_path)
        }
        (LaunchTarget::LocalDylib(dylib_path), None) => {
            run_desktop_preview_with_options(dylib_path, config.options)
        }
        (LaunchTarget::Pair(pair_cfg), Some(screenshot_path)) => {
            render_paired_headless_screenshot(pair_cfg, config.options, screenshot_path)
        }
        (LaunchTarget::Pair(pair_cfg), None) => {
            run_paired_desktop_preview(pair_cfg, config.options)
        }
    };

    if let Err(err) = result {
        eprintln!("nve-skia-shell exited with error: {err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nve_app_scene::AppPresence;

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|v| (*v).to_string()).collect()
    }

    #[test]
    fn parses_positional_dylib_and_all_flags() {
        let cfg = parse_args(s(&[
            "target/debug/libapp.dylib",
            "--ws",
            "ws://127.0.0.1:9000",
            "--frame0",
            "/tmp/frame0.nve2",
            "--screenshot",
            "/tmp/out.ppm",
            "--width",
            "960",
            "--height",
            "640",
            "--scale",
            "2.0",
            "--inspector",
            "--no-hud",
        ]))
        .unwrap()
        .expect("parsed config");

        assert_eq!(
            cfg.target,
            LaunchTarget::LocalDylib(PathBuf::from("target/debug/libapp.dylib"))
        );
        assert_eq!(cfg.options.ws_url.as_deref(), Some("ws://127.0.0.1:9000"));
        assert_eq!(
            cfg.options.frame0_path,
            Some(PathBuf::from("/tmp/frame0.nve2"))
        );
        assert_eq!(cfg.screenshot_path, Some(PathBuf::from("/tmp/out.ppm")));
        assert_eq!(cfg.options.width, 960.0);
        assert_eq!(cfg.options.height, 640.0);
        assert_eq!(cfg.options.scale_factor, 2.0);
        assert!(cfg.options.inspector);
        assert!(!cfg.options.show_hud);
    }

    #[test]
    fn parses_pair_connect_flags_without_local_dylib() {
        let cfg = parse_args(s(&[
            "--pair-connect",
            "127.0.0.1:8091",
            "--pair-token",
            "nve-deadbeef-12345678",
            "--pair-transport",
            "udp",
            "--screenshot",
            "/tmp/paired.png",
            "--width",
            "393",
            "--height",
            "852",
        ]))
        .unwrap()
        .expect("parsed pair config");

        assert_eq!(
            cfg.target,
            LaunchTarget::Pair(PairConnectConfig::new(
                "127.0.0.1:8091",
                "nve-deadbeef-12345678",
                NveWireTransportKind::Quic,
            ))
        );
        assert_eq!(cfg.options.ws_url, None);
        assert_eq!(cfg.screenshot_path, Some(PathBuf::from("/tmp/paired.png")));
        assert_eq!(cfg.options.width, 393.0);
        assert_eq!(cfg.options.height, 852.0);

        // Default transport is Auto (Happy-Eyeballs) when omitted on bare host:port.
        let ws_default = parse_args(s(&[
            "--pair-connect",
            "127.0.0.1:8092",
            "--pair-token",
            "tok",
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(
            ws_default.target,
            LaunchTarget::Pair(PairConnectConfig::new(
                "127.0.0.1:8092",
                "tok",
                NveWireTransportKind::Auto,
            ))
        );

        let quic_inferred = parse_args(s(&[
            "--pair-connect",
            "quic://127.0.0.1:8091",
            "--pair-token",
            "tok",
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(
            quic_inferred.target,
            LaunchTarget::Pair(PairConnectConfig::new(
                "quic://127.0.0.1:8091",
                "tok",
                NveWireTransportKind::Quic,
            ))
        );
    }

    #[test]
    fn parses_help_and_rejects_invalid_args() {
        assert_eq!(parse_args(s(&["--help"])).unwrap(), None);
        assert_eq!(parse_args(s(&["-h"])).unwrap(), None);
        assert!(parse_args(s(&[])).is_err());
        assert!(parse_args(s(&["--pair-connect", "127.0.0.1:8092"])).is_err());
        assert!(parse_args(s(&[
            "--pair-connect",
            "127.0.0.1:8092",
            "--pair-token",
            "tok",
            "--pair-transport",
            "bogus-proto"
        ]))
        .is_err());
        assert!(parse_args(s(&["libapp.dylib", "--frame0"])).is_err());
        assert!(parse_args(s(&["libapp.dylib", "--width", "0"])).is_err());
        assert!(parse_args(s(&["libapp.dylib", "--bogus"])).is_err());
    }

    #[test]
    fn parses_layout_engine_flag() {
        let yoga = parse_args(s(&["libapp.dylib", "--layout", "yoga"]))
            .unwrap()
            .unwrap();
        assert_eq!(yoga.options.layout_engine, LayoutEngineChoice::Yoga);
        let taffy = parse_args(s(&["libapp.dylib", "--layout", "taffy"]))
            .unwrap()
            .unwrap();
        assert_eq!(taffy.options.layout_engine, LayoutEngineChoice::Taffy);
        assert!(parse_args(s(&["libapp.dylib", "--layout", "bogus"])).is_err());
    }

    #[test]
    fn parses_presence_flag() {
        let std_cfg = parse_args(s(&["libapp.dylib", "--presence", "standard"]))
            .unwrap()
            .unwrap();
        assert_eq!(std_cfg.options.presence, AppPresence::Standard);
        let acc_cfg = parse_args(s(&["libapp.dylib", "--presence", "accessory"]))
            .unwrap()
            .unwrap();
        assert_eq!(acc_cfg.options.presence, AppPresence::Accessory);
        let adp_cfg = parse_args(s(&["libapp.dylib", "--presence=adaptive"]))
            .unwrap()
            .unwrap();
        assert_eq!(adp_cfg.options.presence, AppPresence::Adaptive);
        assert!(parse_args(s(&["libapp.dylib", "--presence", "bogus"])).is_err());
    }

    #[test]
    fn parses_backend_flag() {
        let auto_cfg = parse_args(s(&["libapp.dylib", "--backend", "auto"]))
            .unwrap()
            .unwrap();
        assert_eq!(
            auto_cfg.options.preferred_backend,
            GpuBackendKind::platform_preferred()
        );
        let metal_cfg = parse_args(s(&["libapp.dylib", "--backend", "metal"]))
            .unwrap()
            .unwrap();
        assert_eq!(metal_cfg.options.preferred_backend, GpuBackendKind::Metal);
        let vulkan_cfg = parse_args(s(&["libapp.dylib", "--backend", "vulkan"]))
            .unwrap()
            .unwrap();
        assert_eq!(vulkan_cfg.options.preferred_backend, GpuBackendKind::Vulkan);
        let d3d_cfg = parse_args(s(&["libapp.dylib", "--backend", "d3d"]))
            .unwrap()
            .unwrap();
        assert_eq!(
            d3d_cfg.options.preferred_backend,
            GpuBackendKind::Direct3D12
        );
        let cpu_cfg = parse_args(s(&["libapp.dylib", "--backend", "cpu"]))
            .unwrap()
            .unwrap();
        assert_eq!(
            cpu_cfg.options.preferred_backend,
            GpuBackendKind::CpuRaster
        );
        assert!(parse_args(s(&["libapp.dylib", "--backend"])).is_err());
        assert!(parse_args(s(&["libapp.dylib", "--backend", "opengl"])).is_err());
    }

    #[test]
    fn ignores_macos_launchservices_psn_and_applies_bundle_defaults() {
        let bundled_dylib = PathBuf::from("/Applications/Demo.app/Contents/Frameworks/libnve_app.dylib");
        let bundle = BundleDefaults {
            dylib_path: Some(bundled_dylib.clone()),
            title: Some("Demo App".to_string()),
            presence: Some(AppPresence::Adaptive),
            width: Some(1024.0),
            height: Some(720.0),
        };

        let cfg = parse_args_with_bundle(s(&["-psn_0_12345"]), Some(bundle.clone()))
            .unwrap()
            .unwrap();
        assert_eq!(cfg.target, LaunchTarget::LocalDylib(bundled_dylib.clone()));
        assert_eq!(cfg.options.ws_url, None);
        assert!(!cfg.options.show_hud);
        assert_eq!(cfg.options.title, "Demo App");
        assert_eq!(cfg.options.presence, AppPresence::Adaptive);
        assert_eq!(cfg.options.width, 1024.0);
        assert_eq!(cfg.options.height, 720.0);

        // Explicit CLI flags override Info.plist defaults and `--ws` keeps HUD enabled unless `--no-hud`.
        let overridden = parse_args_with_bundle(
            s(&[
                "-psn_0_54321",
                "--ws",
                "ws://127.0.0.1:9001",
                "--width",
                "800",
                "--height",
                "600",
                "--presence=standard",
            ]),
            Some(bundle.clone()),
        )
        .unwrap()
        .unwrap();
        assert_eq!(overridden.target, LaunchTarget::LocalDylib(bundled_dylib.clone()));
        assert_eq!(overridden.options.ws_url.as_deref(), Some("ws://127.0.0.1:9001"));
        assert!(overridden.options.show_hud);
        assert_eq!(overridden.options.presence, AppPresence::Standard);
        assert_eq!(overridden.options.width, 800.0);
        assert_eq!(overridden.options.height, 600.0);

        // `--ws <url> --no-ws` must disable HUD because the effective `ws_url` is `None`.
        let ws_then_no_ws = parse_args_with_bundle(
            s(&["--ws", "ws://127.0.0.1:9001", "--no-ws"]),
            Some(bundle.clone()),
        )
        .unwrap()
        .unwrap();
        assert_eq!(ws_then_no_ws.options.ws_url, None);
        assert!(!ws_then_no_ws.options.show_hud);

        // Bundled `.app` without `libnve_app.dylib` still applies Info.plist defaults for `--pair-connect` / `--dylib`.
        let no_dylib_bundle = BundleDefaults { dylib_path: None, ..bundle };
        let paired = parse_args_with_bundle(
            s(&["--pair-connect", "127.0.0.1:8091", "--pair-token", "tok"]),
            Some(no_dylib_bundle.clone()),
        )
        .unwrap()
        .unwrap();
        assert!(matches!(paired.target, LaunchTarget::Pair(_)));
        assert!(!paired.options.show_hud);
        assert_eq!(paired.options.title, "Demo App");
        assert_eq!(paired.options.width, 1024.0);
        assert_eq!(paired.options.height, 720.0);

        assert!(parse_args_with_bundle(s(&["-psn_0_1"]), Some(no_dylib_bundle)).is_err());
    }
}
