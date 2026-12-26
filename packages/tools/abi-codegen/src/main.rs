//! Host ABI generation, with an optional second pass for workspace spec bindings.

use nativeview_abi_codegen::CODEGEN_TEMPLATES_REL;
use std::path::PathBuf;

fn main() {
    let mut check = false;
    let mut quiet = false;
    let mut with_specs = false;
    let mut out = PathBuf::from(".");

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "codegen" | "abi" => {}
            "--check" => check = true,
            "--with-specs" => with_specs = true,
            "-q" | "--quiet" => quiet = true,
            "--out" => {
                let Some(dir) = args.next() else {
                    eprintln!("error: `--out` requires a directory path");
                    std::process::exit(2);
                };
                out = PathBuf::from(dir);
            }
            "-h" | "--help" => {
                println!(
                    "Usage: nativeview-abi-codegen [--check] [--out <DIR>] [--quiet] [--with-specs]"
                );
                println!(
                    "  --with-specs  Also process per-crate bindings (requires a checkout root)."
                );
                return;
            }
            other => {
                eprintln!("error: unexpected argument '{other}'");
                std::process::exit(2);
            }
        }
    }

    // Specs write into their owning crates. Never let an ABI overlay redirect
    // the spec pass back into the invoking checkout through nv_checkout's fallback.
    if with_specs && !(out.join(CODEGEN_TEMPLATES_REL).is_dir() && out.join("Cargo.toml").is_file())
    {
        eprintln!("error: --with-specs requires a NativeView checkout root as --out");
        std::process::exit(2);
    }

    match nativeview_abi_codegen::run_codegen_abi(&out, check) {
        Ok(paths) => {
            if !quiet {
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
        }
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(1);
        }
    }
    if with_specs {
        let paths = nativeview_abi_codegen::run_codegen_specs(&out, check).unwrap_or_else(|err| {
            eprintln!("{err}");
            std::process::exit(1);
        });
        if !quiet {
            let verb = if check { "Verified" } else { "Synced" };
            println!("{verb} {} per-crate spec binding file(s).", paths.len());
        }
    }
}
