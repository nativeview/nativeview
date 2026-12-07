//! `nv codegen` — pure-`nativeview-codegen` user commands (`hybrid`, `import-rn`, `export`) and
//! monorepo `cargo xtask codegen abi` dispatch helper for local SDK checkouts.

use std::path::{Path, PathBuf};
use std::process::Command;

use clap::Subcommand;
use nativeview_codegen::{ExportTarget, HybridTarget};

use crate::cargo_env::NvSdkRoot;

/// CLI subcommands under `nv codegen`.
#[derive(Subcommand)]
pub enum CodegenAction {
    /// Parse a declarative Rust `#[nativeview_hybrid_spec]` spec file and emit binary FFI bindings.
    Hybrid {
        /// Path to the declarative Rust `#[nativeview_hybrid_spec]` spec file (`.rs`).
        spec: PathBuf,
        /// Target language(s): `rust`, `cpp`, `swift`, `kotlin`, `dart`, `ts`, or `all` (comma-separated allowed).
        #[arg(long, default_value = "all")]
        target: String,
        /// Output root directory (each target writes into `<out>/<target>/`).
        #[arg(long, default_value = "generated/hybrid")]
        out: PathBuf,
    },
    /// Parse a React Native `*NativeComponent.{ts,js}` or `Native*.{ts,js}` spec and emit zero-JS Rust bindings (plus a C++20 host interface for TurboModules).
    ImportRn {
        /// Path to the React Native TypeScript/Flow spec file.
        spec: PathBuf,
        /// Output directory for the generated files.
        #[arg(long, default_value = "generated/import-rn")]
        out: PathBuf,
    },
    /// Export `#[nv_hybrid_view]` declarations from a Rust `#[nativeview_hybrid_spec]` file into native wrappers.
    Export {
        /// Path to the declarative Rust `#[nativeview_hybrid_spec]` spec file (`.rs`).
        spec: PathBuf,
        /// Target framework(s): `rn`, `nitro-ui`, `web`, `swiftui`, `compose`, `flutter`, or `all` (comma-separated allowed).
        #[arg(long, default_value = "all")]
        target: String,
        /// Output root directory (each target writes into `<out>/<target>/`).
        #[arg(long, default_value = "generated/export")]
        out: PathBuf,
    },
}

/// Parses a comma-separated list of export framework targets (or `"all"`).
pub fn parse_export_targets(target: &str) -> Result<Vec<ExportTarget>, String> {
    if target.trim().eq_ignore_ascii_case("all") {
        return Ok(ExportTarget::ALL.to_vec());
    }
    let mut out = Vec::new();
    for part in target.split(',') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            return Err("empty target name in comma-separated list".into());
        }
        let parsed = ExportTarget::from_name(trimmed)
            .map_err(|e| format!("invalid target '{trimmed}': {e}"))?;
        out.push(parsed);
    }
    Ok(out)
}

/// Parses a comma-separated list of hybrid binding language targets (or `"all"`).
pub fn parse_hybrid_targets(target: &str) -> Result<Vec<HybridTarget>, String> {
    if target.trim().eq_ignore_ascii_case("all") {
        return Ok(HybridTarget::ALL.to_vec());
    }
    let mut out = Vec::new();
    for part in target.split(',') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            return Err("empty hybrid target name in comma-separated list".into());
        }
        let parsed = HybridTarget::from_name(trimmed).ok_or_else(|| {
            format!(
                "invalid hybrid target '{trimmed}' (expected rust, cpp, swift, kotlin, dart, ts, or all)"
            )
        })?;
        out.push(parsed);
    }
    Ok(out)
}

/// Ensures generated host ABI headers exist for `sdk_root`:
/// - Packaged SDKs (`sdk-manifest.json` with `prebuilt_codegen: true`) are strictly read-only:
///   skips codegen and verifies the pre-materialized `nv_abi.generated.h` header is present.
/// - Local monorepo checkouts invoke `cargo run --locked -q -p nativeview-xtask -- codegen abi`.
pub fn ensure_sdk_abi_headers(sdk_root: &NvSdkRoot) -> Result<(), String> {
    if sdk_root.has_prebuilt_codegen() {
        let abi_header = sdk_root
            .path()
            .join("packages/core/host-cxx/include/nv/generated/nv_abi.generated.h");
        if !abi_header.is_file() {
            return Err(format!(
                "packaged SDK at '{}' declares prebuilt_codegen=true but '{}' is missing (run `nv sdk verify` or reinstall with `nv sdk install`)",
                sdk_root.path().display(),
                abi_header.display()
            ));
        }
        return Ok(());
    }
    let xtask_manifest = sdk_root.path().join("packages/tools/xtask/Cargo.toml");
    if !xtask_manifest.is_file() {
        return Err(format!(
            "SDK root '{}' has neither `sdk-manifest.json` (`prebuilt_codegen: true`) nor `packages/tools/xtask/Cargo.toml`",
            sdk_root.path().display()
        ));
    }
    let mut cmd = Command::new("cargo");
    cmd.current_dir(sdk_root.path());
    crate::cargo_env::apply_default_public_cache_env(&mut cmd, sdk_root.path());
    cmd.args(["run"]);
    if sdk_root.path().join("Cargo.lock").is_file() {
        cmd.arg("--locked");
    }
    cmd.args(["-q", "-p", "nativeview-xtask", "--", "codegen", "abi"]);
    let status = cmd
        .status()
        .map_err(|e| format!("failed to run `cargo xtask codegen abi`: {e}"))?;
    if !status.success() {
        return Err(format!("`cargo xtask codegen abi` exited with {status}"));
    }
    Ok(())
}

/// Runs `nv codegen export` for `spec_path`, emitting framework wrappers into `out_root`.
pub fn run_codegen_export(
    spec_path: &Path,
    target: &str,
    out_root: &Path,
) -> Result<Vec<(ExportTarget, PathBuf, Vec<PathBuf>)>, String> {
    let targets = parse_export_targets(target)?;
    let spec = nativeview_codegen::parse_hybrid_rust_spec_file(spec_path)
        .map_err(|e| format!("hybrid spec parse failed for {}: {e}", spec_path.display()))?;
    if spec.views.is_empty() {
        return Err(format!(
            "export failed for {}: spec declares no #[nv_hybrid_view] traits",
            spec_path.display()
        ));
    }
    let bundles = nativeview_codegen::export_all_targets(&spec, &targets)
        .map_err(|e| format!("export failed for {}: {e}", spec_path.display()))?;

    let mut summary = Vec::with_capacity(bundles.len());
    for bundle in bundles {
        let target_dir = out_root.join(bundle.target.dir_name());
        let written = bundle
            .write_to_dir(&target_dir)
            .map_err(|e| format!("failed writing {} output: {e}", bundle.target.dir_name()))?;
        summary.push((bundle.target, target_dir, written));
    }
    Ok(summary)
}

/// Runs `nv codegen hybrid` for `spec_path`, emitting generated bindings into `out_root`.
pub fn run_codegen_hybrid(
    spec_path: &Path,
    target: &str,
    out_root: &Path,
) -> Result<Vec<(HybridTarget, PathBuf, Vec<PathBuf>)>, String> {
    let targets = parse_hybrid_targets(target)?;
    let spec = nativeview_codegen::parse_hybrid_rust_spec_file(spec_path)
        .map_err(|e| format!("hybrid spec parse failed for {}: {e}", spec_path.display()))?;
    let outputs = nativeview_codegen::generate_hybrid_all(&spec, &targets)
        .map_err(|e| format!("hybrid codegen failed for {}: {e}", spec_path.display()))?;

    let mut summary = Vec::with_capacity(outputs.len());
    for bundle in outputs {
        let target_dir = out_root.join(bundle.target.dir_name());
        let written = bundle
            .write_to_dir(&target_dir)
            .map_err(|e| format!("failed writing {} output: {e}", bundle.target.dir_name()))?;
        summary.push((bundle.target, target_dir, written));
    }
    Ok(summary)
}

/// Executes a parsed [`CodegenAction`] subcommand and prints a file summary to stdout.
pub fn cmd_codegen(action: CodegenAction) {
    match action {
        CodegenAction::Hybrid { spec, target, out } => {
            let summary = run_codegen_hybrid(&spec, &target, &out).unwrap_or_else(|e| {
                eprintln!("{e}");
                std::process::exit(1);
            });
            for (tgt, target_dir, written) in summary {
                println!(
                    "[{}] wrote {} file(s) -> {}",
                    tgt.dir_name(),
                    written.len(),
                    target_dir.display()
                );
                for path in written {
                    println!("  - {}", path.display());
                }
            }
        }
        CodegenAction::ImportRn { spec, out } => {
            let generated = nativeview_codegen::import_rn_file(&spec).unwrap_or_else(|e| {
                eprintln!("import-rn failed for {}: {e}", spec.display());
                std::process::exit(1);
            });
            let written = generated.write_to_dir(&out).unwrap_or_else(|e| {
                eprintln!("failed writing output to {}: {e}", out.display());
                std::process::exit(1);
            });
            println!("Generated {} files in {}:", written.len(), out.display());
            for path in written {
                println!("  - {}", path.display());
            }
        }
        CodegenAction::Export { spec, target, out } => {
            let summary = run_codegen_export(&spec, &target, &out).unwrap_or_else(|e| {
                eprintln!("{e}");
                std::process::exit(1);
            });
            for (tgt, target_dir, written) in summary {
                println!(
                    "[{}] wrote {} file(s) -> {}",
                    tgt.dir_name(),
                    written.len(),
                    target_dir.display()
                );
                for path in written {
                    println!("  - {}", path.display());
                }
            }
        }
    }
}
