//! Native static-site builder & validator binary for `examples/nativeview-docs-site`.
//!
//! Invoked by `cargo nv docs {check,build}` (keeping `packages/tools/cli` completely free of
//! compile-time dependencies on `examples/*`, `nativeview-docs`, and `nativeview-ui`).

#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

#[cfg(not(target_arch = "wasm32"))]
mod api_pages;
#[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
mod bento_export;
#[cfg(not(target_arch = "wasm32"))]
mod build;
#[cfg(not(target_arch = "wasm32"))]
mod check;
#[cfg(not(target_arch = "wasm32"))]
mod crate_svgs;
#[cfg(not(target_arch = "wasm32"))]
mod document;
#[cfg(not(target_arch = "wasm32"))]
mod examples;
#[cfg(not(target_arch = "wasm32"))]
mod islands;
#[cfg(not(target_arch = "wasm32"))]
mod machine_readable;
#[cfg(not(target_arch = "wasm32"))]
mod readme_svgs;
#[cfg(not(target_arch = "wasm32"))]
mod ssg_assets;
#[cfg(not(target_arch = "wasm32"))]
mod wasm_bundle;

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if let Err(err) = run(&args) {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, PartialEq, Eq)]
enum ParsedCommand {
    Check {
        content: std::path::PathBuf,
    },
    Build(build::BuildOptions),
    Bento {
        out: std::path::PathBuf,
        module: Option<String>,
    },
}

#[cfg(not(target_arch = "wasm32"))]
fn require_os_arg<'a>(args: &'a [std::ffi::OsString], idx: usize, flag: &str) -> Result<&'a std::ffi::OsStr, String> {
    args.get(idx)
        .map(std::ffi::OsString::as_os_str)
        .ok_or_else(|| format!("missing value for {flag}"))
}

#[cfg(not(target_arch = "wasm32"))]
fn require_utf8_arg(args: &[std::ffi::OsString], idx: usize, flag: &str) -> Result<String, String> {
    let raw = require_os_arg(args, idx, flag)?;
    raw.to_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("value for {flag} must be valid UTF-8"))
}

#[cfg(not(target_arch = "wasm32"))]
fn parse_args(args: &[std::ffi::OsString]) -> Result<ParsedCommand, String> {
    use std::path::PathBuf;

    let Some(cmd_raw) = args.first() else {
        return Err(
            "usage: nativeview-docs-site <check|build> [--content <DIR>] [--out <DIR>] ...".to_owned(),
        );
    };
    let Some(cmd) = cmd_raw.to_str() else {
        return Err(format!(
            "unknown subcommand '{}' (expected `check` or `build`)",
            cmd_raw.to_string_lossy()
        ));
    };

    match cmd {
        "check" => {
            let mut content = PathBuf::from("docs/content");
            let mut i = 1;
            while i < args.len() {
                match args[i].to_str() {
                    Some("--content") => {
                        i += 1;
                        content = PathBuf::from(require_os_arg(args, i, "--content")?);
                    }
                    _ => {
                        return Err(format!(
                            "unknown flag for `check`: {}",
                            args[i].to_string_lossy()
                        ));
                    }
                }
                i += 1;
            }
            Ok(ParsedCommand::Check { content })
        }
        "build" => {
            let mut opts = build::BuildOptions {
                content: PathBuf::from("docs/content"),
                out: PathBuf::from("dist/docs"),
                base_path: String::new(),
                site_url: nativeview_docs_site::site::SITE_URL.to_owned(),
                skip_wasm: false,
                strict_tools: false,
                wasm: None,
                web_engine: wasm_bundle::DocsWebEngine::Wasm,
                web_shell_dist: None,
                with_examples: false,
                target_dir: None,
                api_index: None,
            };
            let mut i = 1;
            while i < args.len() {
                match args[i].to_str() {
                    Some("--content") => {
                        i += 1;
                        opts.content = PathBuf::from(require_os_arg(args, i, "--content")?);
                    }
                    Some("--out") => {
                        i += 1;
                        opts.out = PathBuf::from(require_os_arg(args, i, "--out")?);
                    }
                    Some("--base-path") => {
                        i += 1;
                        opts.base_path = require_utf8_arg(args, i, "--base-path")?;
                    }
                    Some("--site-url") => {
                        i += 1;
                        opts.site_url = require_utf8_arg(args, i, "--site-url")?;
                    }
                    Some("--skip-wasm") => opts.skip_wasm = true,
                    Some("--strict-tools") => opts.strict_tools = true,
                    Some("--wasm") => {
                        i += 1;
                        opts.wasm = Some(PathBuf::from(require_os_arg(args, i, "--wasm")?));
                    }
                    Some("--web-engine") => {
                        i += 1;
                        let raw = require_utf8_arg(args, i, "--web-engine")?;
                        opts.web_engine = wasm_bundle::DocsWebEngine::parse(&raw)?;
                    }
                    Some("--web-shell-dist") => {
                        i += 1;
                        opts.web_shell_dist =
                            Some(PathBuf::from(require_os_arg(args, i, "--web-shell-dist")?));
                    }
                    Some("--with-examples") => opts.with_examples = true,
                    Some("--target-dir") => {
                        i += 1;
                        opts.target_dir =
                            Some(PathBuf::from(require_os_arg(args, i, "--target-dir")?));
                    }
                    Some("--api-index") => {
                        i += 1;
                        opts.api_index =
                            Some(PathBuf::from(require_os_arg(args, i, "--api-index")?));
                    }
                    _ => {
                        return Err(format!(
                            "unknown flag for `build`: {}",
                            args[i].to_string_lossy()
                        ));
                    }
                }
                i += 1;
            }
            Ok(ParsedCommand::Build(opts))
        }
        "bento" => {
            let mut out = PathBuf::from("dist/docs");
            let mut module = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].to_str() {
                    Some("--out") => {
                        i += 1;
                        out = PathBuf::from(require_os_arg(args, i, "--out")?);
                    }
                    Some("--module") => {
                        i += 1;
                        module = Some(require_utf8_arg(args, i, "--module")?);
                    }
                    _ => {
                        return Err(format!(
                            "unknown flag for `bento`: {}",
                            args[i].to_string_lossy()
                        ));
                    }
                }
                i += 1;
            }
            Ok(ParsedCommand::Bento { out, module })
        }
        other => Err(format!(
            "unknown subcommand '{other}' (expected `check`, `build`, or `bento`)"
        )),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn run(args: &[std::ffi::OsString]) -> Result<(), String> {
    match parse_args(args)? {
        ParsedCommand::Check { content } => check::run_check(&content),
        ParsedCommand::Build(opts) => build::run_build(&opts).map(|_| ()),
        ParsedCommand::Bento { out, module } => {
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            {
                let assets = bento_export::emit_bento_assets(&out, module.as_deref())?;
                for (name, bytes) in &assets {
                    let kind = if name.ends_with(".svg") { "SVG" } else { "PNG" };
                    println!("  {kind}: assets/{name} ({:.1} KiB)", *bytes as f64 / 1024.0);
                }
                Ok(())
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            {
                let _ = (out, module);
                Err("`bento` asset export is only available on desktop targets".to_owned())
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::ffi::OsString;
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn parse_args_preserves_os_paths_including_non_utf8_unix_bytes() {
        #[cfg(unix)]
        let exotic_path = {
            use std::os::unix::ffi::OsStringExt;
            OsString::from_vec(b"/tmp/docs-\xff-dir".to_vec())
        };
        #[cfg(not(unix))]
        let exotic_path = OsString::from("/tmp/docs-dir");

        let check_cmd = parse_args(&[
            OsString::from("check"),
            OsString::from("--content"),
            exotic_path.clone(),
        ])
        .expect("parse check with OsString path");
        assert_eq!(
            check_cmd,
            ParsedCommand::Check {
                content: PathBuf::from(&exotic_path),
            }
        );

        let build_cmd = parse_args(&[
            OsString::from("build"),
            OsString::from("--out"),
            exotic_path.clone(),
            OsString::from("--target-dir"),
            exotic_path.clone(),
            OsString::from("--skip-wasm"),
        ])
        .expect("parse build with OsString paths");
        match build_cmd {
            ParsedCommand::Build(opts) => {
                assert_eq!(opts.out, PathBuf::from(&exotic_path));
                assert_eq!(opts.target_dir, Some(PathBuf::from(&exotic_path)));
                assert!(opts.skip_wasm);
            }
            other => panic!("expected Build, got {other:?}"),
        }

        assert!(parse_args(&[]).is_err());
        assert!(parse_args(&[OsString::from("bogus")]).is_err());
        assert!(parse_args(&[OsString::from("check"), OsString::from("--content")]).is_err());
    }
}
