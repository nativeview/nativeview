//! `nativeview-tui-shell`: standalone terminal host shell for Native View Engine apps.

mod app_scene;
mod cli;
mod clipboard;
mod demo;
mod dispatch;
mod host;
mod session;
mod systems;
#[cfg(test)]
mod host_dylib_tests;
#[cfg(test)]
mod tests;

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

    let theme = cfg.theme.or_else(|| {
        std::env::var("NV_COLOR_SCHEME")
            .ok()
            .and_then(|raw| nativeview_abi::ColorScheme::parse(&raw))
    });

    let screen_mode = cfg.screen_mode();
    let result = if let Some(out_path) = cfg.screenshot_path {
        session::run_headless_screenshot(
            &cfg.target,
            cfg.width,
            cfg.height,
            &out_path,
            theme,
            &cfg.props,
            screen_mode,
        )
    } else {
        session::run_interactive(&cfg.target, cfg.ws_url, theme, &cfg.props, screen_mode)
    };

    if let Err(err) = result {
        eprintln!("nativeview-tui-shell error: {err}");
        std::process::exit(1);
    }
}
