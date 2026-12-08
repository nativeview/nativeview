//! Lean CLI entrypoint for `nativeview-abi-codegen` (`[--check] [--out <DIR>] [--quiet]`).

use std::path::PathBuf;

fn main() {
    let mut check = false;
    let mut quiet = false;
    let mut out = PathBuf::from(".");

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "codegen" | "abi" => {}
            "--check" => check = true,
            "-q" | "--quiet" => quiet = true,
            "--out" => {
                let Some(dir) = args.next() else {
                    eprintln!("error: `--out` requires a directory path");
                    std::process::exit(2);
                };
                out = PathBuf::from(dir);
            }
            "-h" | "--help" => {
                println!("Usage: nativeview-abi-codegen [--check] [--out <DIR>] [--quiet]");
                return;
            }
            other => {
                eprintln!("error: unexpected argument '{other}'");
                std::process::exit(2);
            }
        }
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
}
