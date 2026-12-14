//! Native View Engine — Skia Desktop Shell CLI (`nativeview-skia-shell`).
//!
//! Thin runnable binary composing [`nativeview_backend_skia_desktop`] with all native OS capability
//! modules and Skia component table systems via [`services::SkiaHostServices`].

mod a11y_adapter;
mod services;
mod adapters;
#[cfg(test)]
mod window;

use std::path::PathBuf;

use services::SkiaHostServices;
use nativeview_abi::{ColorRgba, ColorScheme};
use nativeview_backend_skia::gpu::GpuBackendKind;
use nativeview_backend_skia_desktop::{
    detect_macos_bundle, fast_launch_now_ns, parse_presence_str, prestart_fast_launch,
    render_headless_screenshot_with_bridge, render_paired_headless_screenshot_with_bridge,
    run_desktop_preview_with_bridge, run_paired_desktop_preview_with_bridge, BundleDefaults,
    DesktopPreviewOptions, LayoutEngineChoice, PairConnectConfig, DEFAULT_WS_URL,
};
use nativeview_inspector_skia::InspectorFlags;
use nativeview_linking::NativeLinking;
use nativeview_wire::NvWireTransportKind;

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
    launch_urls: Vec<String>,
}

const USAGE: &str = "\
Usage:
  nativeview-skia-shell <dylib_path> [OPTIONS]
  nativeview-skia-shell --pair-connect <host:port> --pair-token <token> [--pair-transport <udp|tcp|ws>] [OPTIONS]

Options:
  --dylib <path>            Path to the compiled NV app cdylib (alternative to positional arg)
  --pair-connect <addr>     Connect as a thin client to a live `nv pair` host (host:port or ws://.../ws/nvd)
  --pair-token <token>      Pairing token printed by `nv pair` (required with --pair-connect)
  --pair-transport <mode>   Live pairing transport: udp, tcp, or ws (default: ws, or inferred from URL scheme)
  --ws <url>                Connect to nv dev WebSocket hot-reload server (default: ws://127.0.0.1:8089)
  --no-ws                   Disable WebSocket hot-reload client
  --frame0 <path.nv02>      Pre-warm Frame-0 NV02 keyframe before dylib load & atomically refresh on exit
  --screenshot <out.png|ppm> Render headlessly to a PNG or P6 PPM file and exit (no window opened)
  --width <px>              Logical window/viewport width (default: 420)
  --height <px>             Logical window/viewport height (default: 780)
  --scale <factor>          HiDPI scale factor for headless rendering (default: 1.0)
  --backend <mode>          Render backend: auto, metal, vulkan, d3d, or cpu (default: auto)
  --layout <taffy|yoga>     Layout engine (default: taffy; yoga requires `--features yoga`)
  --presence <mode>         App presence: standard, accessory, or adaptive (default: standard)
  --prop <key=value>        Pass a string launch prop to the loaded app via set_props (repeatable)
  --demo <slug>             Deep-link into a named demo/section via set_props(\"demo\", slug)
  --theme <dark|light>      Override initial color scheme & forward set_props(\"theme\", ...)
  --chrome <full|minimal>   Forward shell chrome density via set_props(\"chrome\", ...)
  --inspector               Start with the live Visual Layout & Recomposition Inspector enabled
  --no-hud                  Hide the top-left hot-reload HUD banner
  --no-fast-launch          Disable macOS SkyLight/AppKit Hyper-Fast Launch pipeline
  --open-url <uri>          Deliver or forward an inbound deep-link URI (repeatable)
  -h, --help                Show this help message";

fn parse_backend_arg(raw: &str) -> Result<GpuBackendKind, String> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("auto") { Ok(GpuBackendKind::platform_preferred()) }
    else if s.eq_ignore_ascii_case("metal") { Ok(GpuBackendKind::Metal) }
    else if s.eq_ignore_ascii_case("vulkan") { Ok(GpuBackendKind::Vulkan) }
    else if s.eq_ignore_ascii_case("d3d") || s.eq_ignore_ascii_case("d3d12") { Ok(GpuBackendKind::Direct3D12) }
    else if s.eq_ignore_ascii_case("cpu") || s.eq_ignore_ascii_case("cpu-raster") || s.eq_ignore_ascii_case("softbuffer") { Ok(GpuBackendKind::CpuRaster) }
    else { Err(format!("invalid --backend '{s}' (expected one of: auto, metal, vulkan, d3d, cpu)")) }
}

fn infer_transport_from_addr(addr: &str) -> Option<NvWireTransportKind> {
    let t = addr.trim();
    let p = |k: &str| t.len() >= k.len() && t.as_bytes()[..k.len()].eq_ignore_ascii_case(k.as_bytes());
    if p("quic://") || p("udp://") { Some(NvWireTransportKind::Quic) }
    else if p("https://") || p("wt://") { Some(NvWireTransportKind::WebTransport) }
    else if p("wss://") { Some(NvWireTransportKind::Wss) }
    else if p("ws://") || p("tcp://") { Some(NvWireTransportKind::Ws) }
    else { None }
}

fn parse_pos_f32(iter: &mut impl Iterator<Item = String>, flag: &str) -> Result<f32, String> {
    let raw = iter.next().ok_or_else(|| format!("{flag} requires a positive number"))?;
    let val = raw.parse::<f32>().map_err(|_| format!("invalid {flag} value: '{raw}'"))?;
    if !val.is_finite() || val <= 0.0 {
        return Err(format!("{flag} must be positive, got '{raw}'"));
    }
    Ok(val)
}

fn parse_theme_str(raw: &str) -> Result<(ColorScheme, &'static str), String> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("dark") {
        Ok((ColorScheme::Dark, "dark"))
    } else if s.eq_ignore_ascii_case("light") {
        Ok((ColorScheme::Light, "light"))
    } else {
        Err(format!("invalid --theme '{s}' (expected 'dark' or 'light')"))
    }
}

fn parse_chrome_str(raw: &str) -> Result<&'static str, String> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("full") {
        Ok("full")
    } else if s.eq_ignore_ascii_case("minimal") {
        Ok("minimal")
    } else {
        Err(format!("invalid --chrome '{s}' (expected 'full' or 'minimal')"))
    }
}

fn upsert_prop(props: &mut Vec<(String, String)>, key: &str, value: String) {
    if let Some((_, existing)) = props.iter_mut().find(|(k, _)| k == key) {
        *existing = value;
    } else {
        props.push((key.to_owned(), value));
    }
}

fn apply_theme_option(options: &mut DesktopPreviewOptions, scheme: ColorScheme, canonical: &'static str) {
    options.initial_color_scheme = Some(scheme);
    options.clear_color = match scheme {
        ColorScheme::Light => ColorRgba::rgb(248, 250, 252),
        ColorScheme::Dark => ColorRgba::rgb(15, 23, 42),
    };
    upsert_prop(&mut options.initial_props, "theme", canonical.to_owned());
}

fn apply_prop_kv(options: &mut DesktopPreviewOptions, raw: &str) -> Result<(), String> {
    let Some((key, val)) = raw.split_once('=') else {
        return Err(format!("invalid --prop '{raw}' (expected key=value)"));
    };
    if key.is_empty() {
        return Err(format!("invalid --prop '{raw}' (key cannot be empty)"));
    }
    upsert_prop(&mut options.initial_props, key, val.to_owned());
    if key == "theme"
        && let Ok((scheme, _)) = parse_theme_str(val)
    {
        options.initial_color_scheme = Some(scheme);
        options.clear_color = match scheme {
            ColorScheme::Light => ColorRgba::rgb(248, 250, 252),
            ColorScheme::Dark => ColorRgba::rgb(15, 23, 42),
        };
    }
    Ok(())
}

fn parse_args_with_bundle<I>(args: I, bundle: Option<BundleDefaults>) -> Result<Option<CliConfig>, String>
where
    I: IntoIterator<Item = String>,
{
    let mut iter = args.into_iter();
    let (mut dylib_path, mut pair_connect, mut pair_token, mut pair_transport) = (None, None, None, None);
    let (mut explicit_ws, mut explicit_w, mut explicit_h, mut explicit_pres) =
        (false, false, false, false);
    let mut options = DesktopPreviewOptions {
        ws_url: Some(DEFAULT_WS_URL.to_string()),
        ..Default::default()
    };
    let mut screenshot_path: Option<PathBuf> = None;
    let mut launch_urls: Vec<String> = Vec::new();

    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            arg if arg.starts_with("-psn_") => {}
            "--dylib" => dylib_path = Some(PathBuf::from(iter.next().ok_or("--dylib requires a path argument")?)),
            "--pair-connect" => pair_connect = Some(iter.next().ok_or("--pair-connect requires a host:port or URL argument")?),
            "--pair-token" => pair_token = Some(iter.next().ok_or("--pair-token requires a pairing token argument")?),
            "--pair-transport" => {
                let raw = iter.next().ok_or("--pair-transport requires one of: udp, tcp, ws")?;
                pair_transport = Some(NvWireTransportKind::parse(&raw).map_err(|_| {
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
            "--prop" => {
                let raw = iter.next().ok_or("--prop requires a key=value argument")?;
                apply_prop_kv(&mut options, &raw)?;
            }
            arg if arg.starts_with("--prop=") => apply_prop_kv(&mut options, &arg["--prop=".len()..])?,
            "--demo" => {
                let raw = iter.next().ok_or("--demo requires a non-empty slug argument")?;
                let slug = raw.trim();
                if slug.is_empty() { return Err("--demo requires a non-empty slug argument".to_owned()); }
                upsert_prop(&mut options.initial_props, "demo", slug.to_owned());
            }
            arg if arg.starts_with("--demo=") => {
                let slug = arg["--demo=".len()..].trim();
                if slug.is_empty() { return Err("--demo requires a non-empty slug argument".to_owned()); }
                upsert_prop(&mut options.initial_props, "demo", slug.to_owned());
            }
            "--theme" => {
                let raw = iter.next().ok_or("--theme requires 'dark' or 'light'")?;
                let (scheme, canonical) = parse_theme_str(&raw)?;
                apply_theme_option(&mut options, scheme, canonical);
            }
            arg if arg.starts_with("--theme=") => {
                let (scheme, canonical) = parse_theme_str(&arg["--theme=".len()..])?;
                apply_theme_option(&mut options, scheme, canonical);
            }
            "--chrome" => {
                let raw = iter.next().ok_or("--chrome requires 'full' or 'minimal'")?;
                let canonical = parse_chrome_str(&raw)?;
                upsert_prop(&mut options.initial_props, "chrome", canonical.to_owned());
            }
            arg if arg.starts_with("--chrome=") => {
                let canonical = parse_chrome_str(&arg["--chrome=".len()..])?;
                upsert_prop(&mut options.initial_props, "chrome", canonical.to_owned());
            }
            "--inspector" => options.initial_debug_overlay_flags = InspectorFlags::ALL.bits(),
            "--no-hud" => options.show_hud = false,
            "--no-fast-launch" => options.disable_fast_launch = true,
            "--open-url" => {
                let raw = iter.next().ok_or("--open-url requires a URI argument")?;
                launch_urls.push(NativeLinking::parse_deep_link_uri(&raw).ok_or_else(|| format!("invalid --open-url URI: '{raw}'"))?.to_owned());
            }
            other if !other.starts_with('-') => {
                if let Some(uri) = NativeLinking::parse_deep_link_uri(other) { launch_urls.push(uri.to_owned()); }
                else if dylib_path.is_none() { dylib_path = Some(PathBuf::from(other)); }
                else { return Err(format!("unknown argument: '{other}'")); }
            }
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
        let token = pair_token.map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
            .ok_or_else(|| "--pair-token is required when using --pair-connect".to_string())?;
        let transport = pair_transport.or_else(|| infer_transport_from_addr(&addr)).unwrap_or(NvWireTransportKind::Auto);
        if !explicit_ws { options.ws_url = None; }
        LaunchTarget::Pair(PairConnectConfig::new(addr, token, transport))
    } else if let Some(dylib_path) = dylib_path {
        LaunchTarget::LocalDylib(dylib_path)
    } else {
        return Err("missing <dylib_path> or --pair-connect <host:port> argument".to_string());
    };

    Ok(Some(CliConfig { target, options, screenshot_path, launch_urls }))
}

fn target_linking_channel(target: &LaunchTarget) -> String {
    match target {
        LaunchTarget::LocalDylib(p) => NativeLinking::scoped_ipc_channel(p.file_stem().and_then(|s| s.to_str()).unwrap_or("app")),
        LaunchTarget::Pair(cfg) => NativeLinking::scoped_ipc_channel(&format!("pair-{}", cfg.addr)),
    }
}

#[cfg(test)]
fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<Option<CliConfig>, String> {
    parse_args_with_bundle(args, None)
}

fn main() {
    let process_start_ns = fast_launch_now_ns();
    let mut config = match parse_args_with_bundle(std::env::args().skip(1), detect_macos_bundle()) {
        Ok(Some(cfg)) => cfg,
        Ok(None) => { println!("{USAGE}"); return; }
        Err(err) => { eprintln!("error: {err}\n\n{USAGE}"); std::process::exit(2); }
    };
    if config.screenshot_path.is_none()
        && nativeview_macos_dmg_installer::maybe_auto_install_from_dmg()
    {
        return;
    }
    config.options.fast_launch_start_ns = process_start_ns;
    if config.options.initial_color_scheme.is_none()
        && let Ok(raw) = std::env::var("NV_COLOR_SCHEME")
    {
        if raw.eq_ignore_ascii_case("light") {
            config.options.initial_color_scheme = Some(ColorScheme::Light);
            config.options.clear_color = ColorRgba::rgb(248, 250, 252);
        } else if raw.eq_ignore_ascii_case("dark") {
            config.options.initial_color_scheme = Some(ColorScheme::Dark);
        }
    }
    let channel = target_linking_channel(&config.target);
    if config.screenshot_path.is_none() && NativeLinking::try_forward_all_to_running_instance(Some(&channel), &config.launch_urls) { return; }
    let _fast_launch_guard = config
        .screenshot_path
        .is_none()
        .then(|| prestart_fast_launch(&config.options));
    nativeview_backend_skia::CosmicTextEngine::prewarm_shared();
    let bridge = SkiaHostServices::with_launch_options(
        Some(channel),
        config.launch_urls,
        config.options.initial_color_scheme,
    );
    let result = match (config.target, config.screenshot_path) {
        (LaunchTarget::LocalDylib(p), Some(shot)) => render_headless_screenshot_with_bridge(p, config.options, shot, bridge),
        (LaunchTarget::LocalDylib(p), None) => run_desktop_preview_with_bridge(p, config.options, bridge),
        (LaunchTarget::Pair(c), Some(shot)) => render_paired_headless_screenshot_with_bridge(c, config.options, shot, bridge),
        (LaunchTarget::Pair(c), None) => run_paired_desktop_preview_with_bridge(c, config.options, bridge),
    };
    if let Err(err) = result { eprintln!("nativeview-skia-shell exited with error: {err}"); std::process::exit(1); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_interop::AppPresence;

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|v| (*v).to_string()).collect()
    }

    #[test]
    fn parses_positional_dylib_and_all_flags() {
        let cfg = parse_args(s(&[
            "target/debug/libapp.dylib",
            "--ws", "ws://127.0.0.1:9000",
            "--frame0", "/tmp/frame0.nv02",
            "--screenshot", "/tmp/out.ppm",
            "--width", "960",
            "--height", "640",
            "--scale", "2.0",
            "--inspector",
            "--no-hud",
            "--no-fast-launch",
        ]))
        .unwrap()
        .expect("parsed config");

        assert_eq!(cfg.target, LaunchTarget::LocalDylib(PathBuf::from("target/debug/libapp.dylib")));
        assert_eq!(cfg.options.ws_url.as_deref(), Some("ws://127.0.0.1:9000"));
        assert_eq!(cfg.options.frame0_path, Some(PathBuf::from("/tmp/frame0.nv02")));
        assert_eq!(cfg.screenshot_path, Some(PathBuf::from("/tmp/out.ppm")));
        assert_eq!(cfg.options.width, 960.0);
        assert_eq!(cfg.options.height, 640.0);
        assert_eq!(cfg.options.scale_factor, 2.0);
        assert_eq!(cfg.options.initial_debug_overlay_flags, InspectorFlags::ALL.bits());
        assert!(!cfg.options.show_hud);
        assert!(cfg.options.disable_fast_launch);
    }

    #[test]
    fn parses_pair_connect_flags_without_local_dylib() {
        let cfg = parse_args(s(&[
            "--pair-connect", "127.0.0.1:8091",
            "--pair-token", "nv-deadbeef-12345678",
            "--pair-transport", "udp",
            "--screenshot", "/tmp/paired.png",
            "--width", "393",
            "--height", "852",
        ]))
        .unwrap()
        .expect("parsed pair config");

        assert_eq!(
            cfg.target,
            LaunchTarget::Pair(PairConnectConfig::new(
                "127.0.0.1:8091", "nv-deadbeef-12345678", NvWireTransportKind::Quic,
            ))
        );
        assert_eq!(cfg.options.ws_url, None);
        assert_eq!(cfg.screenshot_path, Some(PathBuf::from("/tmp/paired.png")));
        assert_eq!(cfg.options.width, 393.0);
        assert_eq!(cfg.options.height, 852.0);

        let ws_default = parse_args(s(&["--pair-connect", "127.0.0.1:8092", "--pair-token", "tok"]))
            .unwrap()
            .unwrap();
        assert_eq!(
            ws_default.target,
            LaunchTarget::Pair(PairConnectConfig::new("127.0.0.1:8092", "tok", NvWireTransportKind::Auto))
        );

        let quic_inferred = parse_args(s(&["--pair-connect", "quic://127.0.0.1:8091", "--pair-token", "tok"]))
            .unwrap()
            .unwrap();
        assert_eq!(
            quic_inferred.target,
            LaunchTarget::Pair(PairConnectConfig::new("quic://127.0.0.1:8091", "tok", NvWireTransportKind::Quic))
        );
    }

    #[test]
    fn parses_help_and_rejects_invalid_args() {
        assert_eq!(parse_args(s(&["--help"])).unwrap(), None);
        assert_eq!(parse_args(s(&["-h"])).unwrap(), None);
        assert!(parse_args(s(&[])).is_err());
        assert!(parse_args(s(&["--pair-connect", "127.0.0.1:8092"])).is_err());
        assert!(parse_args(s(&["--pair-connect", "127.0.0.1:8092", "--pair-token", "tok", "--pair-transport", "bogus-proto"])).is_err());
        assert!(parse_args(s(&["libapp.dylib", "--frame0"])).is_err());
        assert!(parse_args(s(&["libapp.dylib", "--width", "0"])).is_err());
        assert!(parse_args(s(&["libapp.dylib", "--bogus"])).is_err());
    }

    #[test]
    fn parses_layout_presence_and_backend_flags() {
        assert_eq!(parse_args(s(&["libapp.dylib", "--layout", "yoga"])).unwrap().unwrap().options.layout_engine, LayoutEngineChoice::Yoga);
        assert_eq!(parse_args(s(&["libapp.dylib", "--layout", "taffy"])).unwrap().unwrap().options.layout_engine, LayoutEngineChoice::Taffy);
        assert!(parse_args(s(&["libapp.dylib", "--layout", "bogus"])).is_err());

        assert_eq!(parse_args(s(&["libapp.dylib", "--presence", "standard"])).unwrap().unwrap().options.presence, AppPresence::Standard);
        assert_eq!(parse_args(s(&["libapp.dylib", "--presence", "accessory"])).unwrap().unwrap().options.presence, AppPresence::Accessory);
        assert_eq!(parse_args(s(&["libapp.dylib", "--presence=adaptive"])).unwrap().unwrap().options.presence, AppPresence::Adaptive);
        assert!(parse_args(s(&["libapp.dylib", "--presence", "bogus"])).is_err());

        assert_eq!(parse_args(s(&["libapp.dylib", "--backend", "auto"])).unwrap().unwrap().options.preferred_backend, GpuBackendKind::platform_preferred());
        assert_eq!(parse_args(s(&["libapp.dylib", "--backend", "metal"])).unwrap().unwrap().options.preferred_backend, GpuBackendKind::Metal);
        assert_eq!(parse_args(s(&["libapp.dylib", "--backend", "vulkan"])).unwrap().unwrap().options.preferred_backend, GpuBackendKind::Vulkan);
        assert_eq!(parse_args(s(&["libapp.dylib", "--backend", "d3d"])).unwrap().unwrap().options.preferred_backend, GpuBackendKind::Direct3D12);
        assert_eq!(parse_args(s(&["libapp.dylib", "--backend", "cpu"])).unwrap().unwrap().options.preferred_backend, GpuBackendKind::CpuRaster);
        assert!(parse_args(s(&["libapp.dylib", "--backend"])).is_err());
        assert!(parse_args(s(&["libapp.dylib", "--backend", "opengl"])).is_err());
    }

    #[test]
    fn ignores_macos_launchservices_psn_and_applies_bundle_defaults() {
        let bundled_dylib = PathBuf::from("/Applications/Demo.app/Contents/Frameworks/libnv_app.dylib");
        let bundle = BundleDefaults {
            dylib_path: Some(bundled_dylib.clone()),
            title: Some("Demo App".to_string()),
            presence: Some(AppPresence::Adaptive),
            width: Some(1024.0),
            height: Some(720.0),
        };
        let cfg = parse_args_with_bundle(s(&["-psn_0_12345"]), Some(bundle.clone())).unwrap().unwrap();
        assert_eq!(cfg.target, LaunchTarget::LocalDylib(bundled_dylib.clone()));
        assert_eq!(cfg.options.ws_url, None);
        assert!(!cfg.options.show_hud);
        assert_eq!(cfg.options.title, "Demo App");
        assert_eq!(cfg.options.presence, AppPresence::Adaptive);
        assert_eq!(cfg.options.width, 1024.0);
        assert_eq!(cfg.options.height, 720.0);

        let overridden = parse_args_with_bundle(
            s(&["-psn_0_54321", "--ws", "ws://127.0.0.1:9001", "--width", "800", "--height", "600", "--presence=standard"]),
            Some(bundle.clone()),
        ).unwrap().unwrap();
        assert_eq!(overridden.options.ws_url.as_deref(), Some("ws://127.0.0.1:9001"));
        assert!(overridden.options.show_hud);
        assert_eq!(overridden.options.presence, AppPresence::Standard);

        let ws_then_no_ws = parse_args_with_bundle(s(&["--ws", "ws://127.0.0.1:9001", "--no-ws"]), Some(bundle.clone())).unwrap().unwrap();
        assert_eq!(ws_then_no_ws.options.ws_url, None);
        assert!(!ws_then_no_ws.options.show_hud);

        let no_dylib_bundle = BundleDefaults { dylib_path: None, ..bundle };
        let paired = parse_args_with_bundle(s(&["--pair-connect", "127.0.0.1:8091", "--pair-token", "tok"]), Some(no_dylib_bundle.clone())).unwrap().unwrap();
        assert!(matches!(paired.target, LaunchTarget::Pair(_)));
        assert!(!paired.options.show_hud);
        assert!(parse_args_with_bundle(s(&["-psn_0_1"]), Some(no_dylib_bundle)).is_err());
    }

    #[test]
    fn parses_launch_deep_links_without_stealing_ws_or_pair_flag_urls() {
        // `--ws` and `--pair-connect` URL values MUST NOT be captured as deep links.
        let ws_only = parse_args(s(&["libapp.so", "--ws", "ws://127.0.0.1:8089"])).unwrap().unwrap();
        assert!(ws_only.launch_urls.is_empty());

        let pair_only = parse_args(s(&[
            "--pair-connect", "quic://127.0.0.1:8091", "--pair-token", "tok",
        ])).unwrap().unwrap();
        assert!(pair_only.launch_urls.is_empty());

        // Trailing deep-link URI after dylib + `--open-url` flag both work cleanly.
        let both = parse_args(s(&[
            "libapp.so", "nv://open/1", "--open-url", "https://nativeview.dev/item/2",
        ])).unwrap().unwrap();
        assert_eq!(both.target, LaunchTarget::LocalDylib(PathBuf::from("libapp.so")));
        assert_eq!(both.launch_urls, s(&["nv://open/1", "https://nativeview.dev/item/2"]));

        // Deep-link URI alone is NOT consumed as `dylib_path`; bundle supplies the dylib.
        assert!(parse_args(s(&["nv://open/1"])).is_err());
        let bundled = BundleDefaults {
            dylib_path: Some(PathBuf::from("/opt/app/libapp.so")),
            title: None, presence: None, width: None, height: None,
        };
        let via_bundle = parse_args_with_bundle(s(&["nv://open/99"]), Some(bundled)).unwrap().unwrap();
        assert_eq!(via_bundle.target, LaunchTarget::LocalDylib(PathBuf::from("/opt/app/libapp.so")));
        assert_eq!(via_bundle.launch_urls, s(&["nv://open/99"]));
        assert!(parse_args(s(&["libapp.so", "--open-url", "not a url"])).is_err());
    }

    #[test]
    fn parses_demo_theme_chrome_and_prop_flags() {
        let cfg = parse_args(s(&[
            "libks.dylib",
            "--demo", "forms",
            "--theme", "LIGHT",
            "--chrome", "Minimal",
            "--prop", "custom=42",
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(cfg.options.initial_color_scheme, Some(ColorScheme::Light));
        assert_eq!(
            cfg.options.initial_props,
            vec![
                ("demo".into(), "forms".into()),
                ("theme".into(), "light".into()),
                ("chrome".into(), "minimal".into()),
                ("custom".into(), "42".into()),
            ]
        );

        let eq = parse_args(s(&[
            "libks.dylib",
            "--demo=overview",
            "--demo=canvas",
            "--theme=dark",
            "--chrome=FULL",
            "--prop=a=b=c",
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(eq.options.initial_color_scheme, Some(ColorScheme::Dark));
        assert_eq!(
            eq.options.initial_props,
            vec![
                ("demo".into(), "canvas".into()),
                ("theme".into(), "dark".into()),
                ("chrome".into(), "full".into()),
                ("a".into(), "b=c".into()),
            ]
        );

        let dup = parse_args(s(&[
            "libks.dylib",
            "--theme", "dark",
            "--prop", "theme=light",
            "--prop", "k=1",
            "--prop", "k=2",
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(dup.options.initial_color_scheme, Some(ColorScheme::Light));
        assert_eq!(
            dup.options.initial_props,
            vec![("theme".into(), "light".into()), ("k".into(), "2".into())]
        );

        let rev = parse_args(s(&[
            "libks.dylib",
            "--prop", "theme=light",
            "--theme", "dark",
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(rev.options.initial_color_scheme, Some(ColorScheme::Dark));
        assert_eq!(rev.options.initial_props, vec![("theme".into(), "dark".into())]);

        for bad in [
            &["libks.dylib", "--demo"][..],
            &["libks.dylib", "--demo", "   "][..],
            &["libks.dylib", "--demo="][..],
            &["libks.dylib", "--theme"][..],
            &["libks.dylib", "--theme", "sepia"][..],
            &["libks.dylib", "--chrome"][..],
            &["libks.dylib", "--chrome=compact"][..],
            &["libks.dylib", "--prop"][..],
            &["libks.dylib", "--prop", "noeq"][..],
            &["libks.dylib", "--prop", "=val"][..],
        ] {
            assert!(parse_args(s(bad)).is_err(), "expected error for {bad:?}");
        }
    }
}
