//! Shared builder for per-module `impl = "rust"` dynamic libraries (`libnativeview_<cap>.{dylib,so,dll}`
//! and `nativeview_<cap>.wasm`).
//!
//! Ensures `libnv_runtime` is built first on native targets so every module library links the
//! shared runtime dynamically without duplicating runtime, codec, or transport code.

use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use clap::Subcommand;

#[derive(Subcommand)]
pub(crate) enum ModuleAction {
    /// Build the loadable library of one or more `impl = "rust"` modules (native cdylib linked
    /// against `libnv_runtime`, or standalone `.wasm` module for web). Prints one path per module.
    Build {
        /// Module capability names (e.g. `storage`, `http`) or full Cargo package names
        /// (`nativeview-storage`).
        #[arg(required = true)]
        names: Vec<String>,
        /// Optional Rust target triple (e.g. `wasm32-unknown-unknown`, `aarch64-linux-android`,
        /// `aarch64-apple-ios-sim`). Defaults to the host target.
        #[arg(long)]
        target: Option<String>,
        /// Build with `--release` (or `--profile wasm-release` when `--target wasm32-unknown-unknown`).
        #[arg(long, default_value_t = false)]
        release: bool,
        /// Optional extra comma-separated Cargo features to enable alongside `cdylib`.
        #[arg(long)]
        features: Option<String>,
        /// Run `wasm-opt -Oz --strip-debug` on the output `.wasm` when targeting `wasm32`.
        #[arg(long, default_value_t = false)]
        wasm_opt: bool,
        /// Override `NV_RUNTIME_INSTALL_NAME` / `NV_MODULE_INSTALL_NAME` for Apple framework
        /// packaging (`@rpath/<Framework>.framework/<Framework>`).
        #[arg(long)]
        framework_name: Option<String>,
    },
}

fn canonical_package(name: &str) -> String {
    if name.starts_with("nativeview-") {
        name.to_owned()
    } else {
        format!("nativeview-{name}")
    }
}

fn lib_stem(package: &str) -> String {
    package.replace('-', "_")
}

fn dylib_filename(stem: &str, target: Option<&str>) -> String {
    let t = target.unwrap_or(env::consts::OS);
    if t.contains("wasm32") {
        format!("{stem}.wasm")
    } else if t.contains("windows") {
        format!("{stem}.dll")
    } else if t.contains("apple") || t.contains("macos") || t.contains("ios") {
        format!("lib{stem}.dylib")
    } else {
        format!("lib{stem}.so")
    }
}

fn target_dir() -> PathBuf {
    env::var_os("CARGO_TARGET_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target"))
}

fn run_checked(cmd: &mut Command, label: &str) -> Result<(), String> {
    let status = cmd
        .status()
        .map_err(|e| format!("failed to spawn {label}: {e}"))?;
    if !status.success() {
        return Err(format!("{label} exited with {status}"));
    }
    Ok(())
}

pub(crate) fn cmd_module(action: ModuleAction) -> ExitCode {
    match run_module(action) {
        Ok(artifacts) => {
            for artifact in artifacts {
                println!("{}", artifact.display());
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("xtask module: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_module(action: ModuleAction) -> Result<Vec<PathBuf>, String> {
    let ModuleAction::Build {
        names,
        target,
        release,
        features,
        wasm_opt,
        framework_name,
    } = action;
    if framework_name.is_some() && names.len() > 1 {
        return Err("--framework-name names one framework: build one module at a time".to_owned());
    }

    let cargo = env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let is_wasm = target.as_deref().is_some_and(|t| t.contains("wasm32"));
    let profile_dir = if is_wasm && release {
        "wasm-release"
    } else if release {
        "release"
    } else {
        "debug"
    };

    let mut out_dir = target_dir();
    if let Some(t) = &target {
        out_dir = out_dir.join(t);
    }
    out_dir = out_dir.join(profile_dir);

    // 1. On native targets, build the shared `libnv_runtime` first so the module links against it.
    if !is_wasm {
        let mut rt_cmd = Command::new(&cargo);
        rt_cmd.args(["build", "--locked", "-p", "nativeview-runtime-cdylib"]);
        if release {
            rt_cmd.arg("--release");
        }
        if let Some(t) = &target {
            rt_cmd.args(["--target", t]);
        }
        if framework_name.is_some() {
            rt_cmd.env(
                "NV_RUNTIME_INSTALL_NAME",
                "@rpath/NvRuntime.framework/NvRuntime",
            );
        }
        run_checked(&mut rt_cmd, "cargo build nativeview-runtime-cdylib")?;
    }

    // 2. Build each module's cdylib linking the shared `libnv_runtime` (or standalone wasm32).
    let feat_arg = match features.as_deref() {
        Some(extra) if !extra.is_empty() => format!("cdylib,{extra}"),
        _ => "cdylib".to_owned(),
    };
    let mut artifacts = Vec::with_capacity(names.len());
    for name in &names {
        let package = canonical_package(name);
        let mut mod_cmd = Command::new(&cargo);
        mod_cmd.env("NV_BUILD_RUST_MODULE", "1");
        if !is_wasm {
            mod_cmd.env("NV_RUNTIME_LIB_DIR", &out_dir);
        }
        if let Some(fw) = &framework_name {
            mod_cmd.env("NV_MODULE_INSTALL_NAME", format!("@rpath/{fw}.framework/{fw}"));
        }
        mod_cmd.args([
            "rustc",
            "--locked",
            "-p",
            &package,
        ]);
        if is_wasm {
            // Standalone `wasm32` Direct-FFI modules instantiate directly without `wasm-bindgen`
            // JS glue; omit default browser-only features (e.g. `web-dom` / `view`).
            mod_cmd.arg("--no-default-features");
        }
        mod_cmd.args([
            "--features",
            &feat_arg,
            "--lib",
            "--crate-type",
            "cdylib",
        ]);
        if is_wasm && release {
            mod_cmd.args(["--profile", "wasm-release"]);
        } else if release {
            mod_cmd.arg("--release");
        }
        if let Some(t) = &target {
            mod_cmd.args(["--target", t]);
        }
        run_checked(&mut mod_cmd, &format!("cargo rustc {package}"))?;

        let artifact = out_dir.join(dylib_filename(&lib_stem(&package), target.as_deref()));
        if !artifact.is_file() {
            return Err(format!(
                "expected built artifact at {}, but it does not exist",
                artifact.display()
            ));
        }

        if is_wasm && wasm_opt {
            optimize_wasm(&artifact)?;
        }
        artifacts.push(artifact);
    }

    Ok(artifacts)
}

fn optimize_wasm(path: &Path) -> Result<(), String> {
    let tmp = path.with_extension("opt.wasm");
    let mut cmd = Command::new("wasm-opt");
    cmd.args(["-Oz", "--strip-debug"])
        .arg(path)
        .arg("-o")
        .arg(&tmp);
    run_checked(&mut cmd, "wasm-opt")?;
    std::fs::rename(&tmp, path).map_err(|e| format!("failed to replace {}: {e}", path.display()))
}
