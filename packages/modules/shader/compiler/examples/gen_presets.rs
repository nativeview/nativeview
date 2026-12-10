//! Generates or verifies the compiled built-in shader preset modules in `packages/modules/shader`
//! from the single-source WESL files in `packages/modules/shader/shaders/*.wesl`.
//!
//! Usage:
//! - `cargo run -p nativeview-shader-compiler --example gen_presets -- --write`
//! - `cargo run -p nativeview-shader-compiler --example gen_presets -- --check`

use std::path::PathBuf;
use std::process::ExitCode;

use nativeview_shader_compiler::generate_builtin_presets_rs;

fn main() -> ExitCode {
    let mut write_mode = false;
    let mut shader_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("compiler crate must live under packages/modules/shader")
        .to_path_buf();

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--write" => write_mode = true,
            "--check" => write_mode = false,
            "--shader-dir" => {
                let Some(dir) = args.next() else {
                    eprintln!("error: --shader-dir requires a path argument");
                    return ExitCode::FAILURE;
                };
                shader_dir = PathBuf::from(dir);
            }
            other => {
                eprintln!("error: unknown argument `{other}` (expected --write | --check | --shader-dir <path>)");
                return ExitCode::FAILURE;
            }
        }
    }

    let shaders_dir = shader_dir.join("shaders");
    let generated = match generate_builtin_presets_rs(&shaders_dir) {
        Ok(files) => files,
        Err(err) => {
            eprintln!("error: failed to compile built-in WESL presets: {err}");
            return ExitCode::FAILURE;
        }
    };

    if write_mode {
        if let Err(err) = generated.write_to_shader_crate(&shader_dir) {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
        for (rel, content) in generated.file_entries() {
            let lines = content.lines().count();
            println!("wrote {rel} ({lines} lines, {} bytes)", content.len());
        }
        return ExitCode::SUCCESS;
    }

    let mut mismatches = Vec::new();
    for (rel, expected) in generated.file_entries() {
        let full = shader_dir.join(rel);
        match std::fs::read_to_string(&full) {
            Ok(actual) if actual == expected => {}
            Ok(_) => mismatches.push(format!("{rel} (out of date)")),
            Err(err) => mismatches.push(format!("{rel} (missing/unreadable: {err})")),
        }
    }

    if mismatches.is_empty() {
        println!("all 7 compiled preset files match packages/modules/shader/shaders/*.wesl");
        ExitCode::SUCCESS
    } else {
        eprintln!("compiled preset drift detected:");
        for m in &mismatches {
            eprintln!("  - {m}");
        }
        eprintln!(
            "regenerate with: cargo run -p nativeview-shader-compiler --example gen_presets -- --write"
        );
        ExitCode::FAILURE
    }
}
