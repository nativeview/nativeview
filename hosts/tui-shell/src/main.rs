//! `nativeview-tui-shell`: shows Native View Engine app libraries in a terminal.

mod cli;
mod demo;

use nativeview_abi::ColorScheme;
use nativeview_backend_tui::TuiBackend;
use nativeview_tui_app::{TuiAppOptions, TuiAppSource, TuiSystems, run, snapshot};

use cli::{CliConfig, LaunchTarget};

/// Every control there is: an app library may use any of them.
const SYSTEMS: TuiSystems = TuiSystems {
    register: register_all_systems,
    set_wake: nativeview::tui::set_shared_image_wake_sink,
};

fn register_all_systems(backend: &mut TuiBackend) {
    nativeview::tui::register_standard_tui_systems(backend);
    nativeview_glass_tui::register_on(backend);
    nativeview_lottie_tui::register_on(backend);
    nativeview_particles_tui::register_on(backend);
    nativeview_camera_tui::register_on(backend);
    nativeview_video_tui::register_on(backend);
}

/// Shows the app, or writes one frame of it: as text, or with colors when the file ends in `.svg`.
fn launch(cfg: CliConfig) -> Result<(), String> {
    let mut options = TuiAppOptions {
        title: None,
        color_scheme: cfg.theme.or_else(|| {
            std::env::var("NV_COLOR_SCHEME")
                .ok()
                .and_then(|raw| ColorScheme::parse(&raw))
        }),
        screen_mode: cfg.screen_mode(),
        screen_reader: if cfg.screen_reader {
            nativeview_tui_app::ScreenReaderMode::Linear
        } else {
            nativeview_tui_app::ScreenReaderMode::Auto
        },
        ws_url: cfg.ws_url,
        props: cfg.props,
    };
    let source = match cfg.target {
        LaunchTarget::Demo => {
            options.title = Some("Native View TUI".to_owned());
            TuiAppSource::from_view(demo::demo_root)
        }
        LaunchTarget::Dylib(path) => TuiAppSource::Dylib(path),
    };
    let Some(out) = cfg.screenshot_path else {
        return run(source, options, SYSTEMS);
    };
    let frame = snapshot(source, &options, SYSTEMS, cfg.width, cfg.height)?;
    let is_svg = out
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"));
    if is_svg && frame.svg.is_empty() {
        return Err("Use a text path or - for a screen reader transcript".to_owned());
    }
    let output = if is_svg { frame.svg } else { frame.text };
    if out.as_os_str() == "-" {
        print!("{output}");
        return Ok(());
    }
    std::fs::write(&out, output)
        .map_err(|e| format!("failed to write screenshot '{}': {e}", out.display()))
}

fn main() {
    let cfg = match cli::parse_args(std::env::args().skip(1)) {
        Ok(Some(cfg)) => cfg,
        Ok(None) => {
            println!("{}", cli::USAGE);
            return;
        }
        Err(err) => {
            eprintln!("error: {err}\n\n{}", cli::USAGE);
            std::process::exit(2);
        }
    };
    if let Err(err) = launch(cfg) {
        eprintln!("nativeview-tui-shell error: {err}");
        std::process::exit(1);
    }
}
