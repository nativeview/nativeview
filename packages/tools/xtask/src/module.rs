//! Shared builder for per-module `impl = "rust"` dynamic libraries (`libnativeview_<cap>.{dylib,so,dll}`
//! and `nativeview_<cap>.wasm`).
//!
//! Ensures `libnv_runtime` is built first on native targets so every module library links the
//! shared runtime dynamically without duplicating runtime, codec, or transport code.

use std::env;
use std::fs;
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

    // 1. On native targets, build the shared `libnv_runtime` first so the module links against it,
    //    then stage only the `nv_runtime` artifact(s) into a dedicated `nv-runtime-lib/` folder so
    //    `-L native=` never points at the entire `target/<profile>/` directory tree.
    let runtime_link_dir = if !is_wasm {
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
        Some(stage_runtime_link_dir(&out_dir, target.as_deref())?)
    } else {
        None
    };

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
        if let Some(link_dir) = &runtime_link_dir {
            mod_cmd.env("NV_RUNTIME_LIB_DIR", link_dir);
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

fn runtime_link_artifacts(target: Option<&str>) -> (&'static str, &'static [&'static str]) {
    let t = target.unwrap_or(env::consts::OS);
    if t.contains("windows") {
        (
            "nv_runtime.dll",
            &[
                "nv_runtime.dll.lib",
                "nv_runtime.lib",
                "libnv_runtime.dll.a",
                "nv_runtime.dll.a",
            ],
        )
    } else if t.contains("apple")
        || t.contains("macos")
        || t.contains("ios")
        || t.contains("tvos")
        || t.contains("watchos")
        || t.contains("visionos")
    {
        ("libnv_runtime.dylib", &[])
    } else {
        ("libnv_runtime.so", &[])
    }
}

fn same_staged_artifact(src: &Path, dst: &Path) -> bool {
    let (Ok(src_meta), Ok(dst_meta)) = (fs::metadata(src), fs::metadata(dst)) else {
        return false;
    };
    if !dst_meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        src_meta.dev() == dst_meta.dev() && src_meta.ino() == dst_meta.ino()
    }
    #[cfg(not(unix))]
    {
        src_meta.len() == dst_meta.len()
            && src_meta.modified().ok() == dst_meta.modified().ok()
            && src_meta.modified().is_ok()
    }
}

fn stage_one_artifact(src: &Path, dst: &Path) -> Result<(), String> {
    if same_staged_artifact(src, dst) {
        return Ok(());
    }
    let file_name = dst
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("nv_runtime");
    let tmp = dst.with_file_name(format!(".{file_name}.{}.tmp", std::process::id()));
    let _ = fs::remove_file(&tmp);
    if fs::hard_link(src, &tmp).is_err() {
        fs::copy(src, &tmp).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!(
                "failed to stage {} into {}: {e}",
                src.display(),
                tmp.display()
            )
        })?;
    }
    if let Err(err) = fs::rename(&tmp, dst) {
        #[cfg(windows)]
        let rename_res = {
            let _ = fs::remove_file(dst);
            fs::rename(&tmp, dst)
        };
        #[cfg(not(windows))]
        let rename_res: Result<(), std::io::Error> = Err(err);

        if let Err(e) = rename_res {
            let _ = fs::remove_file(&tmp);
            return Err(format!(
                "failed to replace staged runtime library {}: {e}",
                dst.display()
            ));
        }
    }
    Ok(())
}

/// Stages only the shared `nv_runtime` link artifact(s) into `<out_dir>/nv-runtime-lib/` so
/// `NV_RUNTIME_LIB_DIR` / `-L native=` never exposes the entire `target/<profile>/` tree to
/// linkers or caching rustc wrappers (`flint`).
fn stage_runtime_link_dir(out_dir: &Path, target: Option<&str>) -> Result<PathBuf, String> {
    let (primary, extras) = runtime_link_artifacts(target);
    let primary_src = out_dir.join(primary);
    if !primary_src.is_file() {
        return Err(format!(
            "expected built runtime library at {}, but it does not exist",
            primary_src.display()
        ));
    }

    let link_dir = out_dir.join("nv-runtime-lib");
    fs::create_dir_all(&link_dir)
        .map_err(|e| format!("failed to create {}: {e}", link_dir.display()))?;

    let mut staged = vec![primary];
    stage_one_artifact(&primary_src, &link_dir.join(primary))?;
    for &extra in extras {
        let src = out_dir.join(extra);
        if src.is_file() {
            stage_one_artifact(&src, &link_dir.join(extra))?;
            staged.push(extra);
        }
    }

    if let Ok(entries) = fs::read_dir(&link_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let keep = entry
                .file_name()
                .to_str()
                .is_some_and(|name| staged.contains(&name));
            if !keep && path.is_file() {
                let _ = fs::remove_file(&path);
            }
        }
    }

    let abs_link_dir = if link_dir.is_relative() {
        env::current_dir()
            .map(|cwd| cwd.join(&link_dir))
            .unwrap_or(link_dir)
    } else {
        link_dir
    };

    Ok(abs_link_dir)
}

fn optimize_wasm(path: &Path) -> Result<(), String> {
    let tmp = path.with_extension("opt.wasm");
    let mut cmd = Command::new("wasm-opt");
    cmd.args(["-Oz", "--strip-debug"])
        .arg(path)
        .arg("-o")
        .arg(&tmp);
    run_checked(&mut cmd, "wasm-opt")?;
    fs::rename(&tmp, path).map_err(|e| format!("failed to replace {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEST_ID: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(label: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
        let id = NEXT_TEST_ID.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!(
            "nv-xtask-module-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    #[test]
    fn stages_only_macos_runtime_dylib_and_prunes_stale_entries()
    -> Result<(), Box<dyn std::error::Error>> {
        let out_dir = temp_dir("macos")?;
        fs::create_dir_all(out_dir.join("deps"))?;
        fs::write(out_dir.join("deps/unrelated.rlib"), b"huge-unrelated")?;
        fs::write(out_dir.join("libnv_runtime.dylib"), b"dylib-v1")?;

        let link_dir = stage_runtime_link_dir(&out_dir, Some("aarch64-apple-darwin"))?;
        assert_eq!(link_dir, out_dir.join("nv-runtime-lib"));

        // Inject a stale sibling to ensure re-staging removes it.
        fs::write(link_dir.join("stale.dylib"), b"old")?;
        let link_dir_again = stage_runtime_link_dir(&out_dir, Some("aarch64-apple-darwin"))?;
        assert_eq!(link_dir_again, link_dir);

        let mut entries: Vec<String> = fs::read_dir(&link_dir)?
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        entries.sort();
        assert_eq!(entries, vec!["libnv_runtime.dylib".to_owned()]);
        assert_eq!(fs::read(link_dir.join("libnv_runtime.dylib"))?, b"dylib-v1");

        // Replacing the source file with a new inode updates the staged artifact.
        let replacement = out_dir.join("libnv_runtime.dylib.new");
        fs::write(&replacement, b"dylib-v2")?;
        fs::rename(&replacement, out_dir.join("libnv_runtime.dylib"))?;
        stage_runtime_link_dir(&out_dir, Some("aarch64-apple-darwin"))?;
        assert_eq!(fs::read(link_dir.join("libnv_runtime.dylib"))?, b"dylib-v2");

        let _ = fs::remove_dir_all(&out_dir);
        Ok(())
    }

    #[test]
    fn stages_windows_dll_and_import_libs_and_errors_when_missing()
    -> Result<(), Box<dyn std::error::Error>> {
        let out_dir = temp_dir("windows")?;
        assert!(stage_runtime_link_dir(&out_dir, Some("x86_64-pc-windows-msvc")).is_err());

        fs::write(out_dir.join("nv_runtime.dll"), b"dll-bytes")?;
        fs::write(out_dir.join("nv_runtime.dll.lib"), b"imp-bytes")?;
        let link_dir = stage_runtime_link_dir(&out_dir, Some("x86_64-pc-windows-msvc"))?;

        let mut entries: Vec<String> = fs::read_dir(&link_dir)?
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        entries.sort();
        assert_eq!(
            entries,
            vec!["nv_runtime.dll".to_owned(), "nv_runtime.dll.lib".to_owned()]
        );
        assert_eq!(fs::read(link_dir.join("nv_runtime.dll.lib"))?, b"imp-bytes");

        let _ = fs::remove_dir_all(&out_dir);
        Ok(())
    }
}
