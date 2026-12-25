use std::env;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_module_build::{
    AppleCoreConfig, WinCoreConfig, compile_apple_core, compile_win_core, native_feature_enabled,
    rerun_if_changed,
};

fn main() -> Result<(), Box<dyn Error>> {
    if !std::path::Path::new("Cargo.toml.orig").exists() {
        nativeview_codegen::build::emit_spec_bindings();
    }
    if !native_feature_enabled() {
        return Ok(());
    }
    const POLICY_H: &str = "cxx/include/nv/clipboard/nv_clipboard_policy.generated.h";
    rerun_if_changed(&[POLICY_H]);

    // On a fresh clone/worktree before `nv codegen abi` has run, provide a bootstrap policy header
    // in `OUT_DIR` so `nativeview-clipboard --features native` still compiles cleanly.
    let out_dir = PathBuf::from(env::var("OUT_DIR")?);
    let bootstrap_inc = if !Path::new(POLICY_H).exists() {
        let fallback = out_dir.join("nv_clipboard_policy.generated.h");
        fs::write(
            &fallback,
            concat!(
                "#ifndef NV_CLIPBOARD_POLICY_GENERATED_H\n",
                "#define NV_CLIPBOARD_POLICY_GENERATED_H\n",
                "#include <stdint.h>\n",
                "#define NV_CLIPBOARD_PNG_SIGNATURE_COUNT 8u\n",
                "static const uint8_t NV_CLIPBOARD_PNG_SIGNATURE[NV_CLIPBOARD_PNG_SIGNATURE_COUNT] = {137, 80, 78, 71, 13, 10, 26, 10};\n",
                "#define NV_CLIPBOARD_MAX_IMAGE_PNG_BYTES 67108864u\n",
                "#define NV_CLIPBOARD_MAX_FILE_LIST_COUNT 4096u\n",
                "#endif\n",
            ),
        )?;
        Some(out_dir)
    } else {
        None
    };
    let extra_inc: Vec<&Path> = bootstrap_inc.as_deref().into_iter().collect();

    compile_apple_core(&AppleCoreConfig {
        source: "apple/Sources/NativeViewClipboardAppleCore/core.m",
        header: "apple/Sources/NativeViewClipboardAppleCore/include/nv/clipboard/apple/core.h",
        include_dir: "apple/Sources/NativeViewClipboardAppleCore/include",
        extra_files: &[],
        extra_includes: &extra_inc,
        defines: &[("NV_CLIP_APPLE_RUST_BUILD", "1")],
        lib_name: "nv_clipboard_apple_core",
        frameworks: &["Foundation"],
        macos_frameworks: &["AppKit"],
        ios_frameworks: &["UIKit"],
    });
    compile_win_core(&WinCoreConfig {
        source: "windows/core.c",
        header: "windows/core.h",
        include_dir: "windows",
        extra_files: &["windows/codec.c"],
        extra_includes: &extra_inc,
        defines: &[("NV_CLIP_WIN_RUST_BUILD", "1")],
        lib_name: "nv_clipboard_win_core",
        link_libs: &["user32", "kernel32"],
    });
    Ok(())
}
