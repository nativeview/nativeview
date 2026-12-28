//! `nv codegen` — pure-`nativeview-codegen` user commands (`hybrid`, `import-rn`, `export`) and
//! monorepo `cargo xtask codegen abi` dispatch helper for local SDK checkouts.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::UNIX_EPOCH;

use clap::Subcommand;
use nativeview_abi::xxh64;
use nativeview_codegen::{ExportTarget, HybridTarget};

use crate::cargo_env::NvSdkRoot;

const ABI_STAMP_SEED: u64 = 0x4E56_4142_4943_4F44;
const ABI_GENERATED_SENTINELS: &[&str] = &[
    "packages/core/host-cxx/include/nv/generated/nv_abi.generated.h",
    "packages/core/host-cxx/include/nv/generated/nv_tables.generated.h",
    "packages/core/host-ts/src/generated/nv_abi.generated.ts",
    "cxx/cmake/NvModuleCatalog.generated.cmake",
];
/// Representative per-crate spec header pairs `(spec_input, generated_header)` verified when the
/// owning module is present in a local SDK checkout, catching ABI-only runs that skipped
/// `--with-specs`.
const SPEC_GENERATED_SENTINELS: &[(&str, &str)] = &[(
    "packages/modules/secure-store/src/spec.rs",
    "packages/modules/secure-store/cxx/include/nv/secure_store/SecureStoreHybridSpec.generated.hpp",
)];

fn collect_abi_input_entries(
    root: &Path,
    dir: &Path,
    include_all_files: bool,
    out: &mut Vec<(String, u64, u64, u32)>,
) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else { continue };
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if meta.is_dir() {
            if matches!(name_str.as_ref(), "target" | "build" | "node_modules" | ".git" | "tests") {
                continue;
            }
            let all_below = include_all_files || name_str == "templates";
            collect_abi_input_entries(root, &path, all_below, out);
        } else if meta.is_file() {
            let relevant = include_all_files
                || name_str == "Cargo.toml"
                || name_str == "build.rs"
                || name_str.ends_with(".rs");
            if !relevant {
                continue;
            }
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let (secs, nanos) = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or((0, 0), |d| (d.as_secs(), d.subsec_nanos()));
            out.push((rel, meta.len(), secs, nanos));
        }
    }
}

/// Computes a fast `xxh64` metadata fingerprint over every source/template/manifest input that
/// feeds `nativeview-abi-codegen` (`< 5 ms` on a warm checkout).
pub fn compute_abi_codegen_stamp(root: &Path) -> String {
    let mut entries = Vec::with_capacity(512);
    for rel_dir in [
        "packages/core/abi",
        "packages/core/abi-macros",
        "packages/core/codec",
        "packages/core/codegen",
        "packages/core/components",
        "packages/core/hybrid-spec",
        "packages/core/tables",
        "packages/core/store",
        "packages/core/engine",
        "packages/core/runtime",
        "packages/tools/host-conformance",
        "packages/tools/abi-codegen",
    ] {
        let dir = root.join(rel_dir);
        if dir.is_dir() {
            collect_abi_input_entries(root, &dir, false, &mut entries);
        }
    }
    for group_rel in ["packages/modules", "packages/framework"] {
        let group_dir = root.join(group_rel);
        if let Ok(rd) = fs::read_dir(&group_dir) {
            for entry in rd.flatten() {
                let pkg_dir = entry.path();
                if !pkg_dir.is_dir() {
                    continue;
                }
                let cargo_toml = pkg_dir.join("Cargo.toml");
                if let Ok(meta) = fs::metadata(&cargo_toml) {
                    let rel = cargo_toml
                        .strip_prefix(root)
                        .unwrap_or(&cargo_toml)
                        .to_string_lossy()
                        .replace('\\', "/");
                    let (secs, nanos) = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map_or((0, 0), |d| (d.as_secs(), d.subsec_nanos()));
                    entries.push((rel, meta.len(), secs, nanos));
                }
                let src_dir = pkg_dir.join("src");
                if src_dir.is_dir() {
                    collect_abi_input_entries(root, &src_dir, false, &mut entries);
                }
            }
        }
    }
    entries.sort();
    let mut buf = Vec::with_capacity(entries.len() * 64);
    buf.extend_from_slice(&(entries.len() as u64).to_le_bytes());
    for (rel, len, secs, nanos) in &entries {
        buf.extend_from_slice(rel.as_bytes());
        buf.push(0);
        buf.extend_from_slice(&len.to_le_bytes());
        buf.extend_from_slice(&secs.to_le_bytes());
        buf.extend_from_slice(&nanos.to_le_bytes());
    }
    let hash = xxh64(&buf, ABI_STAMP_SEED);
    format!("v2:{hash:016x}")
}

fn abi_stamp_path(root: &Path) -> PathBuf {
    let target_dir = crate::cargo_env::resolve_cargo_target_dir_or_fallback(root);
    let canon = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let root_hash = xxh64(canon.to_string_lossy().as_bytes(), ABI_STAMP_SEED);
    target_dir
        .join("nv-generated")
        .join(format!("abi-codegen-{root_hash:016x}.stamp"))
}

fn all_abi_sentinels_present(root: &Path) -> bool {
    ABI_GENERATED_SENTINELS.iter().all(|rel| root.join(rel).is_file())
        && SPEC_GENERATED_SENTINELS
            .iter()
            .all(|(spec, generated)| !root.join(spec).is_file() || root.join(generated).is_file())
}

fn abi_codegen_stamp_is_fresh(root: &Path, expected_stamp: &str) -> bool {
    if std::env::var("NV_FORCE_CODEGEN")
        .ok()
        .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes" | "YES"))
    {
        return false;
    }
    if !all_abi_sentinels_present(root) {
        return false;
    }
    let stamp_path = abi_stamp_path(root);
    fs::read_to_string(&stamp_path)
        .ok()
        .is_some_and(|s| s.trim() == expected_stamp)
}

/// CLI subcommands under `nv codegen`.
#[derive(Subcommand)]
pub enum CodegenAction {
    /// Parse a declarative Rust `#[nativeview_hybrid_spec]` spec file and emit binary FFI bindings.
    Hybrid {
        /// Path to the declarative Rust `#[nativeview_hybrid_spec]` spec file (`.rs`).
        spec: PathBuf,
        /// Target language(s): `cpp`, `swift`, `kotlin`, `dart`, `ts`, or `all` (comma-separated allowed).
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
                "invalid hybrid target '{trimmed}' (expected cpp, swift, kotlin, dart, ts, or all)"
            )
        })?;
        out.push(parsed);
    }
    Ok(out)
}

fn abi_codegen_invocations(locked: bool, use_lean: bool) -> Vec<(Vec<&'static str>, &'static str)> {
    let build = |extra: &[&'static str]| {
        let mut args = vec!["run"];
        if locked {
            args.push("--locked");
        }
        args.extend_from_slice(extra);
        args
    };
    if use_lean {
        vec![(
            build(&["-q", "-p", "nativeview-abi-codegen", "--", "--with-specs", "--quiet"]),
            "cargo run -p nativeview-abi-codegen --with-specs",
        )]
    } else {
        vec![
            (
                build(&["-q", "-p", "nativeview-xtask", "--", "codegen", "abi"]),
                "cargo xtask codegen abi",
            ),
            (
                build(&["-q", "-p", "nativeview-xtask", "--", "codegen", "specs"]),
                "cargo xtask codegen specs",
            ),
        ]
    }
}

/// Ensures generated host ABI and per-crate spec headers exist for `sdk_root`:
/// - Packaged SDKs (`sdk-manifest.json` with `prebuilt_codegen: true`) are strictly read-only:
///   skips codegen and verifies the pre-materialized `nv_abi.generated.h` header is present.
/// - Local monorepo checkouts check a fast input-metadata stamp (`< 5 ms` when warm) and only
///   invoke the lean `nativeview-abi-codegen --with-specs` binary (falling back to
///   `nativeview-xtask`) when ABI/spec/template inputs changed or generated sentinels are missing.
pub fn ensure_sdk_abi_headers(sdk_root: &NvSdkRoot) -> Result<(), String> {
    ensure_sdk_abi_headers_logged(sdk_root, None)
}

/// Same as [`ensure_sdk_abi_headers`], routing any `cargo run` subprocess output through
/// `log_sink` when provided so background dev rebuilds never write onto an active TUI terminal.
pub fn ensure_sdk_abi_headers_logged(
    sdk_root: &NvSdkRoot,
    log_sink: Option<&crate::cargo_env::LogLineSink>,
) -> Result<(), String> {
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
    let root = sdk_root.path();
    let lean_manifest = root.join("packages/tools/abi-codegen/Cargo.toml");
    let xtask_manifest = root.join("packages/tools/xtask/Cargo.toml");
    let use_lean = lean_manifest.is_file();
    if !use_lean && !xtask_manifest.is_file() {
        return Err(format!(
            "SDK root '{}' has neither `sdk-manifest.json` (`prebuilt_codegen: true`) nor `packages/tools/abi-codegen/Cargo.toml`",
            root.display()
        ));
    }
    let stamp = compute_abi_codegen_stamp(root);
    if abi_codegen_stamp_is_fresh(root, &stamp) {
        return Ok(());
    }
    let locked = root.join("Cargo.lock").is_file();
    for (args, label) in abi_codegen_invocations(locked, use_lean) {
        let mut cmd = Command::new("cargo");
        cmd.current_dir(root);
        crate::cargo_env::apply_default_public_cache_env(&mut cmd, root);
        cmd.args(args);
        crate::cargo_env::run_command_output_logged(&mut cmd, label, log_sink)?;
    }
    let stamp_path = abi_stamp_path(root);
    if let Some(parent) = stamp_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(&stamp_path, format!("{stamp}\n"));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abi_codegen_stamp_invalidates_on_input_change_and_missing_sentinels() {
        let tmp = std::env::temp_dir().join(format!(
            "nv_abi_stamp_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("packages/core/abi/src")).unwrap();
        fs::create_dir_all(tmp.join("packages/modules/camera/src")).unwrap();
        fs::write(tmp.join("packages/core/abi/src/lib.rs"), "pub const A: u32 = 1;\n").unwrap();
        fs::write(tmp.join("packages/modules/camera/Cargo.toml"), "[package]\nname = \"camera\"\n").unwrap();
        fs::write(tmp.join("packages/modules/camera/src/spec.rs"), "// spec\n").unwrap();

        let stamp1 = compute_abi_codegen_stamp(&tmp);
        assert_eq!(stamp1, compute_abi_codegen_stamp(&tmp), "stamp must be deterministic");
        assert!(
            !abi_codegen_stamp_is_fresh(&tmp, &stamp1),
            "stamp must miss when generated sentinels are absent"
        );

        for rel in ABI_GENERATED_SENTINELS {
            let p = tmp.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, "// generated\n").unwrap();
        }
        let stamp_file = abi_stamp_path(&tmp);
        fs::create_dir_all(stamp_file.parent().unwrap()).unwrap();
        fs::write(&stamp_file, format!("{stamp1}\n")).unwrap();
        assert!(
            abi_codegen_stamp_is_fresh(&tmp, &stamp1),
            "stamp must hit when inputs match and sentinels exist"
        );

        // Adding a spec module without its generated header must invalidate freshness even if the
        // stamp file matches, catching ABI-only runs that skipped `--with-specs`.
        let (spec_rel, gen_rel) = SPEC_GENERATED_SENTINELS[0];
        let spec_path = tmp.join(spec_rel);
        fs::create_dir_all(spec_path.parent().unwrap()).unwrap();
        fs::write(&spec_path, "// secure-store spec\n").unwrap();
        let stamp_with_spec = compute_abi_codegen_stamp(&tmp);
        fs::write(&stamp_file, format!("{stamp_with_spec}\n")).unwrap();
        assert!(
            !abi_codegen_stamp_is_fresh(&tmp, &stamp_with_spec),
            "missing per-crate spec header must force codegen"
        );
        let gen_path = tmp.join(gen_rel);
        fs::create_dir_all(gen_path.parent().unwrap()).unwrap();
        fs::write(&gen_path, "// generated spec\n").unwrap();
        assert!(
            abi_codegen_stamp_is_fresh(&tmp, &stamp_with_spec),
            "stamp must hit once per-crate spec header is present"
        );

        // Editing a module spec changes size -> invalidates stamp.
        fs::write(
            tmp.join("packages/modules/camera/src/spec.rs"),
            "// spec updated with extra content\n",
        )
        .unwrap();
        let stamp2 = compute_abi_codegen_stamp(&tmp);
        assert_ne!(stamp_with_spec, stamp2, "spec change must invalidate stamp");
        assert!(!abi_codegen_stamp_is_fresh(&tmp, &stamp2));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn abi_codegen_invocations_include_per_crate_specs() {
        let lean = abi_codegen_invocations(true, true);
        assert_eq!(lean.len(), 1);
        assert_eq!(
            lean[0].0,
            vec!["run", "--locked", "-q", "-p", "nativeview-abi-codegen", "--", "--with-specs", "--quiet"]
        );

        let fallback = abi_codegen_invocations(false, false);
        assert_eq!(fallback.len(), 2);
        assert_eq!(fallback[0].0, vec!["run", "-q", "-p", "nativeview-xtask", "--", "codegen", "abi"]);
        assert_eq!(fallback[1].0, vec!["run", "-q", "-p", "nativeview-xtask", "--", "codegen", "specs"]);
    }
}
