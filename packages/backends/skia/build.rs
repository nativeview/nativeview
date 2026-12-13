//! Compiles the tiny `GrContextOptions::PersistentCache` C++ ABI bridge on Unix when a Ganesh
//! GPU backend (`skia-metal` / `skia-vulkan`) is enabled.

use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=src/gpu/pso/cache_bridge.cpp");
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_SKIA_METAL");
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_SKIA_VULKAN");
    println!("cargo:rerun-if-env-changed=CXX");

    let is_unix = env::var_os("CARGO_CFG_UNIX").is_some();
    let has_ganesh = env::var_os("CARGO_FEATURE_SKIA_METAL").is_some()
        || env::var_os("CARGO_FEATURE_SKIA_VULKAN").is_some();
    if !is_unix || !has_ganesh {
        return;
    }

    let Some(out_dir_os) = env::var_os("OUT_DIR") else {
        eprintln!("OUT_DIR not set by cargo");
        std::process::exit(1);
    };
    let out_dir = PathBuf::from(out_dir_os);
    let obj = out_dir.join("cache_bridge.o");
    let lib = out_dir.join("libnv_skia_pso_cache.a");
    let cxx = env::var("CXX").unwrap_or_else(|_| "c++".to_string());

    let mut compile = Command::new(&cxx);
    compile.args(["-std=c++17", "-O2", "-fno-exceptions", "-fno-rtti", "-fPIC"]);
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
        let mac_arch = match arch.as_str() {
            "aarch64" => Some("arm64"),
            "x86_64" => Some("x86_64"),
            _ => None,
        };
        if let Some(a) = mac_arch {
            compile.args(["-arch", a]);
        }
        let min_ver = env::var("MACOSX_DEPLOYMENT_TARGET")
            .unwrap_or_else(|_| if arch == "aarch64" { "11.0".into() } else { "10.15".into() });
        compile.arg(format!("-mmacosx-version-min={min_ver}"));
    }
    compile.args(["-c", "src/gpu/pso/cache_bridge.cpp", "-o"]);
    compile.arg(&obj);
    let status = match compile.status() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("failed to spawn C++ compiler `{cxx}`: {e}");
            std::process::exit(1);
        }
    };
    if !status.success() {
        eprintln!("`{cxx}` failed compiling cache_bridge.cpp");
        std::process::exit(1);
    }

    let ar = env::var("AR").unwrap_or_else(|_| "ar".to_string());
    let ar_status = match Command::new(&ar).arg("crs").arg(&lib).arg(&obj).status() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("failed to spawn `{ar}`: {e}");
            std::process::exit(1);
        }
    };
    if !ar_status.success() {
        eprintln!("`{ar}` failed archiving libnv_skia_pso_cache.a");
        std::process::exit(1);
    }

    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-lib=static=nv_skia_pso_cache");
}
