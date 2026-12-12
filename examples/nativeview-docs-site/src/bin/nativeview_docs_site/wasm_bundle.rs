//! `wasm32-unknown-unknown` `wasm-release` build + `wasm-bindgen` + `wasm-opt` pipeline for
//! `examples/nativeview-docs-site`.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// File stem of the docs-site cdylib and of everything `wasm-bindgen` writes for it
/// (`<stem>.js`, `<stem>_bg.wasm`).
pub(crate) const BUNDLE_STEM: &str = "nativeview_docs_site";

pub(crate) fn build_wasm_hydration_bundle(
    repo_root: &Path,
    target_dir: &Path,
    out_dir: &Path,
) -> Result<(usize, Option<usize>), String> {
    println!("==> Compiling nativeview-docs-site (wasm32-unknown-unknown, wasm-release)...");
    let out = Command::new("cargo")
        .current_dir(repo_root)
        .env("CARGO_TARGET_DIR", target_dir)
        .args([
            "rustc",
            "--locked",
            "-p",
            "nativeview-docs-site",
            "--lib",
            "--crate-type",
            "cdylib",
            "--no-default-features",
            "--features",
            "web",
            "--target",
            "wasm32-unknown-unknown",
            "--profile",
            "wasm-release",
            "--message-format=json-render-diagnostics",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("failed to invoke cargo for wasm32 build: {e}"))?;
    if !out.status.success() {
        return Err(format!("cargo wasm32 build failed with status {}", out.status));
    }

    let wasm_input = parse_cdylib_artifact_from_json(&out.stdout, BUNDLE_STEM, ".wasm")?;
    if !wasm_input.is_file() {
        return Err(format!(
            "expected compiled WASM artifact at {}",
            wasm_input.display()
        ));
    }

    let assets_dir = out_dir.join("assets");
    fs::create_dir_all(&assets_dir)
        .map_err(|e| format!("failed to create {}: {e}", assets_dir.display()))?;

    let wasm_bindgen = env::var("WASM_BINDGEN").unwrap_or_else(|_| "wasm-bindgen".to_string());
    println!(
        "==> Running {wasm_bindgen} --target web -> {}",
        assets_dir.display()
    );
    let bg_status = Command::new(&wasm_bindgen)
        .args(["--target", "web", "--no-typescript", "--out-dir"])
        .arg(&assets_dir)
        .arg(&wasm_input)
        .status()
        .map_err(|e| {
            format!(
                "failed to run '{wasm_bindgen}' (install with `cargo install wasm-bindgen-cli`): {e}"
            )
        })?;
    if !bg_status.success() {
        return Err(format!("wasm-bindgen failed with status {bg_status}"));
    }

    let wasm_out = assets_dir.join(format!("{BUNDLE_STEM}_bg.wasm"));
    let wasm_opt = env::var("WASM_OPT").unwrap_or_else(|_| "wasm-opt".to_string());
    let opt_tmp = assets_dir.join(format!("{BUNDLE_STEM}_bg.opt.wasm"));
    if let Ok(opt_status) = Command::new(&wasm_opt)
        .args([
            "-Oz",
            "--enable-bulk-memory",
            "--enable-nontrapping-float-to-int",
            "--enable-sign-ext",
            "--enable-mutable-globals",
        ])
        .arg(&wasm_out)
        .arg("-o")
        .arg(&opt_tmp)
        .status()
    {
        if opt_status.success() && opt_tmp.is_file() {
            let _ = fs::rename(&opt_tmp, &wasm_out);
        } else {
            let _ = fs::remove_file(&opt_tmp);
        }
    }

    let raw_bytes = fs::metadata(&wasm_out)
        .map_err(|e| format!("failed to stat {}: {e}", wasm_out.display()))?
        .len() as usize;

    let gzip_bytes = Command::new("gzip")
        .args(["-9", "-c"])
        .arg(&wasm_out)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| o.stdout.len());

    Ok((raw_bytes, gzip_bytes))
}

fn parse_cdylib_artifact_from_json(
    stdout: &[u8],
    lib_name: &str,
    suffix: &str,
) -> Result<PathBuf, String> {
    let normalized = lib_name.replace('-', "_");
    let mut found: Option<PathBuf> = None;
    for line in stdout.split(|&b| b == b'\n') {
        if line.is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_slice::<serde_json::Value>(line) else {
            continue;
        };
        if msg.get("reason").and_then(serde_json::Value::as_str) != Some("compiler-artifact") {
            continue;
        }
        let matches_target = msg
            .pointer("/target/name")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|n| n.replace('-', "_") == normalized);
        if !matches_target {
            continue;
        }
        let is_cdylib = msg
            .pointer("/target/crate_types")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|a| a.iter().any(|v| v.as_str() == Some("cdylib")))
            || msg
                .pointer("/target/kind")
                .and_then(serde_json::Value::as_array)
                .is_some_and(|a| a.iter().any(|v| v.as_str() == Some("cdylib")));
        if !is_cdylib {
            continue;
        }
        if let Some(files) = msg.get("filenames").and_then(serde_json::Value::as_array) {
            for f in files.iter().filter_map(serde_json::Value::as_str) {
                if f.ends_with(suffix) {
                    found = Some(PathBuf::from(f));
                }
            }
        }
    }
    found.ok_or_else(|| {
        format!("cargo JSON output contained no `cdylib` artifact ending with '{suffix}' for '{lib_name}'")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_cdylib_artifact_from_json_handles_custom_target_and_windows_import_libs() {
        let json = br#"
{"reason":"compiler-artifact","target":{"kind":["cdylib"],"crate_types":["cdylib"],"name":"nativeview_studio_workspace"},"filenames":["/t/aarch64-apple-darwin/debug/libnativeview_studio_workspace.dylib"]}
{"reason":"compiler-artifact","target":{"kind":["cdylib"],"crate_types":["cdylib"],"name":"nativeview_example_kitchen_sink"},"filenames":["C:\\t\\x86_64-pc-windows-msvc\\debug\\nativeview_example_kitchen_sink.dll.lib","C:\\t\\x86_64-pc-windows-msvc\\debug\\nativeview_example_kitchen_sink.dll"]}
"#;
        assert_eq!(
            parse_cdylib_artifact_from_json(json, "nativeview-studio-workspace", ".dylib").unwrap(),
            PathBuf::from("/t/aarch64-apple-darwin/debug/libnativeview_studio_workspace.dylib")
        );
        assert_eq!(
            parse_cdylib_artifact_from_json(json, "nativeview_example_kitchen_sink", ".dll").unwrap(),
            PathBuf::from(r"C:\t\x86_64-pc-windows-msvc\debug\nativeview_example_kitchen_sink.dll")
        );
        assert!(parse_cdylib_artifact_from_json(json, "missing", ".dylib").is_err());
    }
}
