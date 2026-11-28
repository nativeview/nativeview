//! Native static-site builder & validator binary for `examples/nve-docs-site`.
//!
//! Invoked by `cargo nve docs {check,build}` (keeping `packages/tools/cli` completely free of
//! compile-time dependencies on `examples/*`, `nve-docs`, and `nve-ui`).

#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

#[cfg(not(target_arch = "wasm32"))]
mod build;
#[cfg(not(target_arch = "wasm32"))]
mod check;
#[cfg(not(target_arch = "wasm32"))]
mod examples;
#[cfg(not(target_arch = "wasm32"))]
mod portal;

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    if let Err(err) = run(std::env::args().skip(1).collect()) {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn run(args: Vec<String>) -> Result<(), String> {
    use std::path::PathBuf;

    let Some(cmd) = args.first().map(String::as_str) else {
        return Err(
            "usage: nve-docs-site <check|build> [--content <DIR>] [--out <DIR>] ...".to_owned(),
        );
    };

    match cmd {
        "check" => {
            let mut content = PathBuf::from("docs/content");
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--content" => {
                        i += 1;
                        let val = args
                            .get(i)
                            .ok_or_else(|| "missing value for --content".to_owned())?;
                        content = PathBuf::from(val);
                    }
                    other => return Err(format!("unknown flag for `check`: {other}")),
                }
                i += 1;
            }
            check::run_check(&content)
        }
        "build" => {
            let mut opts = build::BuildOptions {
                content: PathBuf::from("docs/content"),
                out: PathBuf::from("dist/docs"),
                base_path: String::new(),
                site_url: "https://samuelscheit.github.io/native-view-engine".to_owned(),
                skip_wasm: false,
                web_shell_dist: None,
                with_examples: false,
                target_dir: None,
            };
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--content" => {
                        i += 1;
                        opts.content = PathBuf::from(
                            args.get(i)
                                .ok_or_else(|| "missing value for --content".to_owned())?,
                        );
                    }
                    "--out" => {
                        i += 1;
                        opts.out = PathBuf::from(
                            args.get(i)
                                .ok_or_else(|| "missing value for --out".to_owned())?,
                        );
                    }
                    "--base-path" => {
                        i += 1;
                        opts.base_path = args
                            .get(i)
                            .ok_or_else(|| "missing value for --base-path".to_owned())?
                            .clone();
                    }
                    "--site-url" => {
                        i += 1;
                        opts.site_url = args
                            .get(i)
                            .ok_or_else(|| "missing value for --site-url".to_owned())?
                            .clone();
                    }
                    "--skip-wasm" => opts.skip_wasm = true,
                    "--web-shell-dist" => {
                        i += 1;
                        opts.web_shell_dist = Some(PathBuf::from(
                            args.get(i)
                                .ok_or_else(|| "missing value for --web-shell-dist".to_owned())?,
                        ));
                    }
                    "--with-examples" => opts.with_examples = true,
                    "--target-dir" => {
                        i += 1;
                        opts.target_dir = Some(PathBuf::from(
                            args.get(i)
                                .ok_or_else(|| "missing value for --target-dir".to_owned())?,
                        ));
                    }
                    other => return Err(format!("unknown flag for `build`: {other}")),
                }
                i += 1;
            }
            build::run_build(&opts).map(|_| ())
        }
        other => Err(format!("unknown subcommand '{other}' (expected `check` or `build`)")),
    }
}
