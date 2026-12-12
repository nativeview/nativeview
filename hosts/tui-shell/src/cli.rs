//! CLI argument parser for `nativeview-tui-shell`, mirroring `hosts/skia-shell` flags where
//! meaningful for terminal hosting.

use std::path::PathBuf;

use nativeview_abi::ColorScheme;

pub(crate) const DEFAULT_WS_URL: &str = "ws://127.0.0.1:8089";
pub(crate) const DEFAULT_COLS: u16 = 80;
pub(crate) const DEFAULT_ROWS: u16 = 24;

pub(crate) const USAGE: &str = "\
Usage:
  nativeview-tui-shell [--demo] [OPTIONS]
  nativeview-tui-shell <dylib_path> [OPTIONS]

Options:
  --demo [<slug>]         Run built-in TUI demo (no arg), or forward set_props(\"demo\", slug)
  --dylib <path>          Path to a compiled NV app cdylib (alternative to positional arg)
  --prop <key=value>      Forward a string launch prop via set_props (repeatable)
  --theme <dark|light>    Override ColorScheme & forward set_props(\"theme\", ...)
  --chrome <full|minimal> Forward shell chrome mode via set_props(\"chrome\", ...)
  --ws <url>              Connect to nv dev WebSocket hot-reload server (client_kind \"tui\")
  --no-ws                 Disable WebSocket hot-reload client
  --width <cols>          Headless terminal width in cells (default: 80)
  --height <rows>         Headless terminal height in cells (default: 24)
  --inline                Render inline in the normal terminal scrollback buffer (no alt screen)
  --max-rows <rows>       Maximum inline view height in rows (enables --inline)
  --screenshot <path>     Render headlessly to a UTF-8 cell-grid text file (`-` for stdout) and exit
  -h, --help              Show this help message";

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
    pub(crate) inline: bool,
    pub(crate) max_rows: Option<u16>,
    pub(crate) screenshot_path: Option<PathBuf>,
    pub(crate) theme: Option<ColorScheme>,
    pub(crate) props: Vec<(String, String)>,
}

impl CliConfig {
    pub(crate) const fn screen_mode(&self) -> nativeview_backend_tui::ScreenMode {
        if self.inline || self.max_rows.is_some() {
            nativeview_backend_tui::ScreenMode::Inline {
                max_rows: self.max_rows,
            }
        } else {
            nativeview_backend_tui::ScreenMode::AltScreen
        }
    }
}

pub(crate) fn parse_theme_str(raw: &str) -> Result<(ColorScheme, &'static str), String> {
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

fn apply_prop_kv(
    props: &mut Vec<(String, String)>,
    theme: &mut Option<ColorScheme>,
    raw: &str,
) -> Result<(), String> {
    let Some((key, val)) = raw.split_once('=') else {
        return Err(format!("invalid --prop '{raw}' (expected key=value)"));
    };
    if key.is_empty() {
        return Err(format!("invalid --prop '{raw}' (key cannot be empty)"));
    }
    upsert_prop(props, key, val.to_owned());
    if key == "theme"
        && let Ok((scheme, _)) = parse_theme_str(val)
    {
        *theme = Some(scheme);
    }
    Ok(())
}

fn parse_pos_u16_str(raw: &str, flag: &str) -> Result<u16, String> {
    let val: u16 = raw
        .parse()
        .map_err(|_| format!("invalid {flag} value '{raw}' (expected 1..=65535)"))?;
    if val == 0 {
        return Err(format!("{flag} must be >= 1"));
    }
    Ok(val)
}

fn parse_pos_u16<I: Iterator<Item = String>>(iter: &mut I, flag: &str) -> Result<u16, String> {
    let raw = iter
        .next()
        .ok_or_else(|| format!("{flag} requires a positive integer argument"))?;
    parse_pos_u16_str(&raw, flag)
}

pub(crate) fn parse_args<I>(args: I) -> Result<Option<CliConfig>, String>
where
    I: IntoIterator<Item = String>,
{
    let mut iter = args.into_iter().peekable();
    let mut dylib: Option<PathBuf> = None;
    let mut ws_url: Option<String> = None;
    let mut disable_ws = false;
    let mut width = DEFAULT_COLS;
    let mut height = DEFAULT_ROWS;
    let mut inline = false;
    let mut max_rows: Option<u16> = None;
    let mut screenshot_path: Option<PathBuf> = None;
    let mut theme: Option<ColorScheme> = None;
    let mut props: Vec<(String, String)> = Vec::new();

    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "--demo" => {
                if iter.peek().is_some_and(|next| !next.starts_with('-')) {
                    let raw = iter.next().unwrap_or_default();
                    let slug = raw.trim();
                    if slug.is_empty() {
                        return Err("--demo requires a non-empty slug argument".to_owned());
                    }
                    upsert_prop(&mut props, "demo", slug.to_owned());
                } else {
                    dylib = None;
                }
            }
            arg if arg.starts_with("--demo=") => {
                let slug = arg["--demo=".len()..].trim();
                if slug.is_empty() {
                    return Err("--demo requires a non-empty slug argument".to_owned());
                }
                upsert_prop(&mut props, "demo", slug.to_owned());
            }
            "--theme" => {
                let raw = iter.next().ok_or("--theme requires 'dark' or 'light'")?;
                let (scheme, canonical) = parse_theme_str(&raw)?;
                theme = Some(scheme);
                upsert_prop(&mut props, "theme", canonical.to_owned());
            }
            arg if arg.starts_with("--theme=") => {
                let (scheme, canonical) = parse_theme_str(&arg["--theme=".len()..])?;
                theme = Some(scheme);
                upsert_prop(&mut props, "theme", canonical.to_owned());
            }
            "--chrome" => {
                let raw = iter.next().ok_or("--chrome requires 'full' or 'minimal'")?;
                let canonical = parse_chrome_str(&raw)?;
                upsert_prop(&mut props, "chrome", canonical.to_owned());
            }
            arg if arg.starts_with("--chrome=") => {
                let canonical = parse_chrome_str(&arg["--chrome=".len()..])?;
                upsert_prop(&mut props, "chrome", canonical.to_owned());
            }
            "--prop" => {
                let raw = iter.next().ok_or("--prop requires a key=value argument")?;
                apply_prop_kv(&mut props, &mut theme, &raw)?;
            }
            arg if arg.starts_with("--prop=") => {
                apply_prop_kv(&mut props, &mut theme, &arg["--prop=".len()..])?;
            }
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
            "--inline" => inline = true,
            "--max-rows" => {
                max_rows = Some(parse_pos_u16(&mut iter, "--max-rows")?);
                inline = true;
            }
            arg if arg.starts_with("--max-rows=") => {
                max_rows = Some(parse_pos_u16_str(
                    &arg["--max-rows=".len()..],
                    "--max-rows",
                )?);
                inline = true;
            }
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
        inline,
        max_rows,
        screenshot_path,
        theme,
        props,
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
        assert_eq!(dylib_cfg.theme, None);
        assert!(dylib_cfg.props.is_empty());

        let with_props = parse_args([
            "--dylib".into(),
            "/tmp/ks.dylib".into(),
            "--demo".into(),
            "forms".into(),
            "--theme".into(),
            "Light".into(),
            "--chrome".into(),
            "minimal".into(),
            "--prop".into(),
            "extra=1".into(),
        ])
        .expect("parse")
        .expect("some");
        assert_eq!(with_props.target, LaunchTarget::Dylib(PathBuf::from("/tmp/ks.dylib")));
        assert_eq!(with_props.theme, Some(ColorScheme::Light));
        assert_eq!(
            with_props.props,
            vec![
                ("demo".into(), "forms".into()),
                ("theme".into(), "light".into()),
                ("chrome".into(), "minimal".into()),
                ("extra".into(), "1".into()),
            ]
        );

        let eq = parse_args([
            "/tmp/ks.dylib".into(),
            "--demo=canvas".into(),
            "--theme=DARK".into(),
            "--chrome=FULL".into(),
            "--prop=k=v".into(),
        ])
        .expect("parse")
        .expect("some");
        assert_eq!(eq.theme, Some(ColorScheme::Dark));
        assert_eq!(
            eq.props,
            vec![
                ("demo".into(), "canvas".into()),
                ("theme".into(), "dark".into()),
                ("chrome".into(), "full".into()),
                ("k".into(), "v".into()),
            ]
        );

        let dup = parse_args([
            "/tmp/ks.dylib".into(),
            "--theme".into(),
            "dark".into(),
            "--prop".into(),
            "theme=light".into(),
            "--prop".into(),
            "k=1".into(),
            "--prop".into(),
            "k=2".into(),
        ])
        .expect("parse")
        .expect("some");
        assert_eq!(dup.theme, Some(ColorScheme::Light));
        assert_eq!(
            dup.props,
            vec![("theme".into(), "light".into()), ("k".into(), "2".into())]
        );

        let rev = parse_args([
            "/tmp/ks.dylib".into(),
            "--prop".into(),
            "theme=light".into(),
            "--theme".into(),
            "dark".into(),
        ])
        .expect("parse")
        .expect("some");
        assert_eq!(rev.theme, Some(ColorScheme::Dark));
        assert_eq!(rev.props, vec![("theme".into(), "dark".into())]);

        for bad in [
            vec!["--theme", "sepia"],
            vec!["--chrome", "compact"],
            vec!["--demo="],
            vec!["--prop", "noeq"],
            vec!["--prop", "=val"],
            vec!["--max-rows", "0"],
            vec!["--max-rows=abc"],
            vec!["--max-rows"],
        ] {
            assert!(
                parse_args(bad.iter().map(|s| (*s).to_owned())).is_err(),
                "expected error for {bad:?}"
            );
        }

        let inline_cfg = parse_args(["--demo".into(), "--inline".into(), "--max-rows".into(), "12".into()])
            .expect("parse")
            .expect("some");
        assert!(inline_cfg.inline);
        assert_eq!(inline_cfg.max_rows, Some(12));
        assert_eq!(
            inline_cfg.screen_mode(),
            nativeview_backend_tui::ScreenMode::Inline { max_rows: Some(12) }
        );

        let inline_eq = parse_args(["--demo".into(), "--max-rows=8".into()])
            .expect("parse")
            .expect("some");
        assert!(inline_eq.inline);
        assert_eq!(inline_eq.max_rows, Some(8));

        let inline_unbounded = parse_args(["--demo".into(), "--inline".into()])
            .expect("parse")
            .expect("some");
        assert!(inline_unbounded.inline);
        assert_eq!(inline_unbounded.max_rows, None);
        assert_eq!(
            inline_unbounded.screen_mode(),
            nativeview_backend_tui::ScreenMode::Inline { max_rows: None }
        );
    }
}
