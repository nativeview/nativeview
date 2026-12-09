use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn collect_cpp_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    paths.sort();

    for path in paths {
        if path.is_dir() {
            collect_cpp_files(&path, out);
        } else if path.extension().and_then(|s| s.to_str()) == Some("cpp") {
            out.push(path);
        }
    }
}

const PINNED_YOGA_REV: &str = include_str!("rev.txt");

fn default_yoga_cache_dir() -> Option<PathBuf> {
    let rev = PINNED_YOGA_REV.trim();
    if rev.is_empty() {
        return None;
    }
    let base = env::var_os("NV_YOGA_CACHE_DIR")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            env::var_os("XDG_CACHE_HOME")
                .filter(|s| !s.is_empty())
                .map(|p| PathBuf::from(p).join("native-view-engine/yoga"))
        })
        .or_else(|| {
            env::var_os("HOME")
                .or_else(|| env::var_os("USERPROFILE"))
                .filter(|s| !s.is_empty())
                .map(|h| PathBuf::from(h).join(".cache/native-view-engine/yoga"))
        })?;
    let dir = base.join(rev);
    (dir.join(".ready").is_file() && dir.join("yoga/yoga/Yoga.h").is_file()).then_some(dir)
}

fn main() {
    println!("cargo::rustc-check-cfg=cfg(nv_has_rn_yoga)");
    println!("cargo:rerun-if-env-changed=RN_REACT_COMMON_DIR");
    println!("cargo:rerun-if-env-changed=RN_COMMON_DIR");
    println!("cargo:rerun-if-env-changed=NV_YOGA_CACHE_DIR");
    println!("cargo:rerun-if-env-changed=XDG_CACHE_HOME");
    println!("cargo:rerun-if-env-changed=HOME");
    println!("cargo:rerun-if-env-changed=USERPROFILE");
    println!("cargo:rerun-if-env-changed=NV_DISABLE_YOGA");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=rev.txt");
    println!("cargo:rerun-if-changed=c_api/shim.cpp");
    println!("cargo:rerun-if-changed=cxx/include/nv/layout_yoga/nv_shim_abi.generated.h");
    println!("cargo:rerun-if-changed=../../core/host-cxx/include/nv/generated/nv_abi.generated.h");

    if env::var_os("CARGO_FEATURE_NATIVE").is_none()
        || env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32")
        || env::var("NV_DISABLE_YOGA").as_deref() == Ok("1")
    {
        return;
    }

    let rn_common = env::var_os("RN_REACT_COMMON_DIR")
        .or_else(|| env::var_os("RN_COMMON_DIR"))
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .or_else(default_yoga_cache_dir);

    let Some(rn_common_dir) = rn_common else {
        return;
    };

    let yoga_root = rn_common_dir.join("yoga");
    let yoga_src = yoga_root.join("yoga");
    if !yoga_src.is_dir() {
        println!(
            "cargo:warning=nativeview-layout-yoga: RN_REACT_COMMON_DIR is set to '{}' but '{}/yoga/yoga' was not found; building without RN Yoga",
            rn_common_dir.display(),
            rn_common_dir.display()
        );
        return;
    }

    let mut cpp_files = Vec::new();
    collect_cpp_files(&yoga_src, &mut cpp_files);
    if cpp_files.is_empty() {
        println!(
            "cargo:warning=nativeview-layout-yoga: no Yoga .cpp sources found under '{}'; building without RN Yoga",
            yoga_src.display()
        );
        return;
    }

    for hdr in [
        Path::new("cxx/include/nv/layout_yoga/nv_shim_abi.generated.h"),
        Path::new("../../core/host-cxx/include/nv/generated/nv_abi.generated.h"),
    ] {
        if !hdr.is_file() {
            println!(
                "cargo::error=nativeview-layout-yoga: missing generated C ABI header '{}'. \
                 Run `cargo xtask codegen abi` first (or set `NV_DISABLE_YOGA=1` to build without RN Yoga).",
                hdr.display()
            );
            std::process::exit(1);
        }
    }

    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++20")
        .include(&yoga_root)
        .include("cxx/include")
        .include("../../core/host-cxx/include")
        .file("c_api/shim.cpp")
        .files(&cpp_files)
        .warnings(false);

    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_env == "msvc" {
        build.flag("/EHsc").flag("/GR");
    } else {
        build.flag("-fexceptions").flag("-frtti");
    }

    build.compile("nv_rn_yoga");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "android" {
        println!("cargo:rustc-link-lib=log");
    }

    println!("cargo:rustc-cfg=nv_has_rn_yoga");
}
