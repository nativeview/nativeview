//! Shared `build.rs` helpers (`cc`-only) for NV native OS capability modules.
//!
//! Consolidates Apple Objective-C, Win32 C, and Linux C / `pkg-config` native core compilation
//! across `packages/modules/*` and `nv new module` templates without pulling in `nativeview-codegen`.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use std::env;
use std::path::Path;
use std::process::Command;

/// Configuration for compiling an Apple Objective-C core (`.m`) on `macos` / `ios`.
#[derive(Debug, Clone, Copy)]
pub struct AppleCoreConfig<'a> {
    pub source: &'a str,
    pub header: &'a str,
    pub include_dir: &'a str,
    pub extra_files: &'a [&'a str],
    pub extra_includes: &'a [&'a Path],
    pub defines: &'a [(&'a str, &'a str)],
    pub lib_name: &'a str,
    pub frameworks: &'a [&'a str],
    pub macos_frameworks: &'a [&'a str],
    pub ios_frameworks: &'a [&'a str],
}

/// Configuration for compiling a Windows C core (`.c`) on `windows`.
#[derive(Debug, Clone, Copy)]
pub struct WinCoreConfig<'a> {
    pub source: &'a str,
    pub header: &'a str,
    pub include_dir: &'a str,
    pub extra_files: &'a [&'a str],
    pub extra_includes: &'a [&'a Path],
    pub defines: &'a [(&'a str, &'a str)],
    pub lib_name: &'a str,
    pub link_libs: &'a [&'a str],
}

/// Configuration for compiling a plain Linux C core (`.c`, no `pkg-config`) on `linux`.
#[derive(Debug, Clone, Copy)]
pub struct LinuxCoreConfig<'a> {
    pub source: &'a str,
    pub header: &'a str,
    pub include_dir: &'a str,
    pub extra_files: &'a [&'a str],
    pub extra_includes: &'a [&'a Path],
    pub defines: &'a [(&'a str, &'a str)],
    pub lib_name: &'a str,
}

/// Configuration for compiling a `pkg-config`-probed Linux C core (`.c`) on native `linux` builds.
#[derive(Debug, Clone, Copy)]
pub struct LinuxPkgCoreConfig<'a> {
    pub pkg: &'a str,
    pub rustc_cfg: &'a str,
    pub source: &'a str,
    pub header: &'a str,
    pub include_dir: &'a str,
    pub extra_files: &'a [&'a str],
    pub extra_includes: &'a [&'a Path],
    pub defines: &'a [(&'a str, &'a str)],
    pub lib_name: &'a str,
}

/// Emits `cargo:rerun-if-env-changed=CARGO_FEATURE_NATIVE` and returns `true` iff the crate's
/// opt-in `native` Cargo feature is enabled.
///
/// Pure-spec clients and dynamically loaded app dylibs leave `native` disabled so they skip all
/// C/ObjC compilation, header watches, and OS framework links.
#[must_use]
pub fn native_feature_enabled() -> bool {
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_NATIVE");
    env::var_os("CARGO_FEATURE_NATIVE").is_some()
}

/// Emits `cargo:rerun-if-changed=<path>` for every path in `paths`.
pub fn rerun_if_changed(paths: &[&str]) {
    for &path in paths {
        println!("cargo:rerun-if-changed={path}");
    }
}

/// Splits whitespace-delimited `pkg-config` stdout text into individual flag tokens.
#[must_use]
pub fn split_pkg_config_flags(raw: &str) -> Vec<String> {
    raw.split_whitespace().map(str::to_owned).collect()
}

/// Queries `pkg-config --cflags` and `--libs` for `pkg` when building native OS module cores in
/// `build.rs`. Returns `None` if `pkg-config` or the package is absent.
#[must_use]
pub fn probe_pkg_config(pkg: &str) -> Option<(Vec<String>, Vec<String>)> {
    let run = |flag: &str| -> Option<Vec<String>> {
        let out = Command::new("pkg-config").args([flag, pkg]).output().ok()?;
        out.status.success().then_some(out.stdout).and_then(|b| {
            String::from_utf8(b)
                .ok()
                .map(|s| split_pkg_config_flags(&s))
        })
    };
    Some((run("--cflags")?, run("--libs")?))
}

fn target_os() -> String {
    env::var("CARGO_CFG_TARGET_OS").unwrap_or_default()
}

/// Compiles an Apple Objective-C core (`.m`) when `CARGO_CFG_TARGET_OS` is `"macos"` or `"ios"`.
///
/// Emits `cargo:rerun-if-changed`, compiles with `-fobjc-arc -Wall -Wextra -Werror`, and emits
/// `cargo:rustc-link-lib=framework=...` directives for shared and OS-specific frameworks.
pub fn compile_apple_core(cfg: &AppleCoreConfig<'_>) -> bool {
    let os = target_os();
    if os != "macos" && os != "ios" {
        return false;
    }
    rerun_if_changed(&[cfg.source, cfg.header]);
    let mut build = cc::Build::new();
    build
        .file(cfg.source)
        .include(cfg.include_dir)
        .flag("-fobjc-arc")
        .flag("-Wall")
        .flag("-Wextra")
        .flag("-Werror");
    for &file in cfg.extra_files {
        println!("cargo:rerun-if-changed={file}");
        build.file(file);
    }
    for &dir in cfg.extra_includes {
        build.include(dir);
    }
    for &(k, v) in cfg.defines {
        build.define(k, v);
    }
    build.compile(cfg.lib_name);
    link_apple_clang_rt(&build);
    for &fw in cfg.frameworks {
        println!("cargo:rustc-link-lib=framework={fw}");
    }
    let os_fws = if os == "macos" {
        cfg.macos_frameworks
    } else {
        cfg.ios_frameworks
    };
    for &fw in os_fws {
        println!("cargo:rustc-link-lib=framework={fw}");
    }
    true
}

/// Maps a Rust Apple target (`CARGO_CFG_TARGET_OS`, `CARGO_CFG_TARGET_ABI`) to the flavor of
/// clang's `libclang_rt.<flavor>.a`; `None` for non-Apple targets.
#[must_use]
pub fn apple_clang_rt_flavor(os: &str, abi: &str) -> Option<&'static str> {
    match (os, abi) {
        ("macos", _) | ("ios", "macabi") => Some("osx"),
        ("ios", "sim") => Some("iossim"),
        ("ios", _) => Some("ios"),
        _ => None,
    }
}

/// Links clang's compiler-rt archive (`libclang_rt.{osx,ios,iossim}.a`) after compiling an Apple
/// Objective-C core with `build`.
///
/// Clang lowers `@available(...)` to calls into compiler-rt's `__isPlatformVersionAtLeast`.
/// rustc links with `-nodefaultlibs`, and std's copy (rust-lang/rust#138944) is dropped by LTO
/// when no Rust code references it, so release binaries fail to link once the deployment target
/// (`MACOSX_DEPLOYMENT_TARGET` / `IPHONEOS_DEPLOYMENT_TARGET`) is below a checked OS version.
/// `-bundle` defers the archive to the final link, which pulls only the members it needs.
///
/// # Panics
/// If the compiler cannot report its resource dir or lacks the archive (non-Apple clang).
pub fn link_apple_clang_rt(build: &cc::Build) {
    let abi = env::var("CARGO_CFG_TARGET_ABI").unwrap_or_default();
    let Some(flavor) = apple_clang_rt_flavor(&target_os(), &abi) else {
        return;
    };
    let compiler = build.get_compiler();
    let cc = compiler.path();
    let out = Command::new(cc)
        .arg("--print-resource-dir")
        .output()
        .expect("run the C compiler with --print-resource-dir");
    assert!(
        out.status.success(),
        "`{} --print-resource-dir` exited with {}",
        cc.display(),
        out.status
    );
    let resource_dir = String::from_utf8(out.stdout).expect("clang resource dir is UTF-8");
    let lib_dir = Path::new(resource_dir.trim()).join("lib/darwin");
    let archive = lib_dir.join(format!("libclang_rt.{flavor}.a"));
    assert!(
        archive.is_file(),
        "{} is missing: Apple cores need Xcode's clang (compiler-rt for `@available`)",
        archive.display()
    );
    println!("cargo:rustc-link-search=native={}", lib_dir.display());
    println!("cargo:rustc-link-lib=static:-bundle=clang_rt.{flavor}");
}

/// Compiles a Windows C core (`.c`) when `CARGO_CFG_TARGET_OS` is `"windows"`.
///
/// Emits `cargo:rerun-if-changed`, applies `/std:c11 /W4 /WX /utf-8` on MSVC or
/// `-std=c11 -Wall -Wextra -Werror` on GNU targets, compiles `cfg.lib_name`, and emits
/// `cargo:rustc-link-lib` directives.
pub fn compile_win_core(cfg: &WinCoreConfig<'_>) -> bool {
    if target_os() != "windows" {
        return false;
    }
    rerun_if_changed(&[cfg.source, cfg.header]);
    let mut build = cc::Build::new();
    build.file(cfg.source).include(cfg.include_dir);
    for &file in cfg.extra_files {
        println!("cargo:rerun-if-changed={file}");
        build.file(file);
    }
    for &dir in cfg.extra_includes {
        build.include(dir);
    }
    for &(k, v) in cfg.defines {
        build.define(k, v);
    }
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        build
            .flag("/std:c11")
            .flag("/W4")
            .flag("/WX")
            .flag("/utf-8");
    } else {
        build
            .flag("-std=c11")
            .flag("-Wall")
            .flag("-Wextra")
            .flag("-Werror");
    }
    build.compile(cfg.lib_name);
    for &lib in cfg.link_libs {
        println!("cargo:rustc-link-lib={lib}");
    }
    true
}

/// Compiles a plain Linux C core (`.c`, no `pkg-config`) when `CARGO_CFG_TARGET_OS` is `"linux"`.
pub fn compile_linux_core(cfg: &LinuxCoreConfig<'_>) -> bool {
    if target_os() != "linux" {
        return false;
    }
    rerun_if_changed(&[cfg.source, cfg.header]);
    let mut build = cc::Build::new();
    build
        .file(cfg.source)
        .include(cfg.include_dir)
        .flag("-Wall")
        .flag("-Wextra")
        .flag("-Werror");
    for &file in cfg.extra_files {
        println!("cargo:rerun-if-changed={file}");
        build.file(file);
    }
    for &dir in cfg.extra_includes {
        build.include(dir);
    }
    for &(k, v) in cfg.defines {
        build.define(k, v);
    }
    build.compile(cfg.lib_name);
    true
}

/// Compiles a `pkg-config`-probed Linux C core (`.c`) on native (`HOST == TARGET`) `"linux"` builds.
///
/// Unconditionally emits `cargo:rustc-check-cfg=cfg(<rustc_cfg>)` on every target OS so
/// `#[cfg(<rustc_cfg>)]` compiles cleanly everywhere, then probes `cfg.pkg` on native Linux builds,
/// applies `-I`/`-D` cflags, emits `-l`/`-L` linker directives, and enables `cfg.rustc_cfg`.
pub fn compile_linux_pkg_core(cfg: &LinuxPkgCoreConfig<'_>) -> bool {
    println!("cargo:rustc-check-cfg=cfg({})", cfg.rustc_cfg);
    if target_os() != "linux" {
        return false;
    }
    let host = env::var("HOST").unwrap_or_default();
    let target = env::var("TARGET").unwrap_or_default();
    if host != target {
        return false;
    }
    let Some((cflags, libs)) = probe_pkg_config(cfg.pkg) else {
        return false;
    };
    rerun_if_changed(&[cfg.source, cfg.header]);
    let mut build = cc::Build::new();
    build
        .file(cfg.source)
        .include(cfg.include_dir)
        .flag("-Wall")
        .flag("-Wextra")
        .flag("-Werror");
    for &file in cfg.extra_files {
        println!("cargo:rerun-if-changed={file}");
        build.file(file);
    }
    for &dir in cfg.extra_includes {
        build.include(dir);
    }
    for &(k, v) in cfg.defines {
        build.define(k, v);
    }
    for token in cflags {
        if let Some(dir) = token.strip_prefix("-I") {
            build.include(dir);
        } else if let Some(def) = token.strip_prefix("-D") {
            if let Some((k, v)) = def.split_once('=') {
                build.define(k, v);
            } else {
                build.define(def, None);
            }
        }
    }
    build.compile(cfg.lib_name);
    for token in libs {
        if let Some(lib) = token.strip_prefix("-l") {
            println!("cargo:rustc-link-lib={lib}");
        } else if let Some(dir) = token.strip_prefix("-L") {
            println!("cargo:rustc-link-search=native={dir}");
        }
    }
    println!("cargo:rustc-cfg={}", cfg.rustc_cfg);
    true
}
