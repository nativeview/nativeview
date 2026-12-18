//! `nv codegen` — host ABI data (delegated to `nativeview-abi-codegen`), hybrid FFI specs,
//! React Native import, and multi-target export.

use std::path::PathBuf;

use clap::Subcommand;
#[cfg(test)]
use nativeview_codegen::{ExportTarget, HybridTarget};

#[cfg(test)]
pub(crate) use nativeview_abi_codegen::{
    abi_generated_files, find_nv_checkout, nv_checkout, workspace_module_layouts, workspace_specs,
    CODEGEN_TEMPLATES_REL, OWNED_GENERATED_ROOTS, OWNED_ROOT_SKIP_DIRS,
};
pub(crate) use nativeview_abi_codegen::{run_codegen_abi, run_codegen_specs};
#[cfg(test)]
pub(crate) use nativeview_cli::codegen::{parse_export_targets, parse_hybrid_targets};
pub(crate) use nativeview_cli::codegen::{run_codegen_export, run_codegen_hybrid};

#[derive(Subcommand)]
pub(crate) enum CodegenAction {
    /// Regenerate (or check for drift in) the core host ABI, word-table, policy, CMake, and XXH64
    /// vector files. Per-crate spec bindings are emitted by each spec crate's `build.rs`
    /// (`cargo xtask codegen specs`).
    Abi {
        /// Verify generated core ABI artifacts match byte-for-byte without writing files.
        #[arg(long, default_value_t = false)]
        check: bool,
        /// Workspace root directory where relative artifact paths are resolved.
        #[arg(long, default_value = ".")]
        out: PathBuf,
    },
    /// Run per-crate spec binding generation (or drift verification with `--check`) across every
    /// workspace spec crate enumerated from Cargo metadata.
    Specs {
        /// Verify every spec crate's generated leaf bindings match byte-for-byte without writing.
        #[arg(long, default_value_t = false)]
        check: bool,
        /// Workspace root directory.
        #[arg(long, default_value = ".")]
        out: PathBuf,
    },
    /// Parse a declarative Rust `#[nv_hybrid_*]` spec file and emit binary FFI bindings.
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

pub(crate) fn cmd_codegen(action: CodegenAction) {
    match action {
        CodegenAction::Abi { check, out } => match run_codegen_abi(&out, check) {
            Ok(paths) => {
                let verb = if check { "Verified" } else { "Generated" };
                println!(
                    "{verb} {} host ABI / table / XXH64 vector file(s) in {} (core_hash=0x{:016X}, runtime_hash=0x{:016X}){}",
                    paths.len(),
                    out.display(),
                    nativeview_abi::NV_CORE_ABI_SCHEMA_HASH,
                    nativeview_abi::NV_RUNTIME_SCHEMA_HASH,
                    if check { "." } else { ":" }
                );
                if !check {
                    for path in paths {
                        println!("  - {}", path.display());
                    }
                }
            }
            Err(err) => {
                eprintln!("{err}");
                std::process::exit(1);
            }
        },
        CodegenAction::Specs { check, out } => match run_codegen_specs(&out, check) {
            Ok(paths) => {
                let verb = if check { "Verified" } else { "Synced" };
                println!("{verb} {} per-crate spec binding file(s).", paths.len());
            }
            Err(err) => {
                eprintln!("{err}");
                std::process::exit(1);
            }
        },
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
mod tests;
