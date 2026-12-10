//! Shared `build.rs` helpers (`cc`-only) for compiling Native View Engine OS capability cores.
//!
//! Capability modules under `packages/modules/*` — and third-party modules scaffolded with
//! `nv new module` — share one tiny, dependency-light compilation pipeline for Objective-C
//! (`.m` on macOS / iOS), Win32 C (`.c` on Windows), and plain or `pkg-config`-probed Linux C
//! cores without pulling in `nativeview-codegen` at build time.
//!
//! Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
//! crate (with `features = ["codegen"]` if re-exporting authoring tools); use
//! `nativeview-module-build` directly in `[build-dependencies]` of a capability module crate.
//!
//! ![Module Platform Host Pipeline](https://nativeview.org/assets/docs/module-platform-host.svg)
//!
//! ## Quick Start
//!
//! Add `nativeview-module-build` as a build dependency:
//!
//! ```toml
//! [build-dependencies]
//! nativeview-module-build = "0.1"
//! ```
//!
//! Then drive your Apple, Windows, and Linux C/Objective-C cores from `build.rs`:
//!
//! ```rust,no_run
//! use nativeview_module_build::{
//!     AppleCoreConfig, LinuxPkgCoreConfig, WinCoreConfig,
//!     compile_apple_core, compile_linux_pkg_core, compile_win_core,
//!     native_feature_enabled,
//! };
//!
//! fn main() {
//!     if !native_feature_enabled() {
//!         return;
//!     }
//!
//!     compile_apple_core(&AppleCoreConfig {
//!         source: "apple/clipboard.m",
//!         header: "include/nv/clipboard/apple/clipboard.h",
//!         include_dir: "include",
//!         extra_files: &[],
//!         extra_includes: &[],
//!         defines: &[],
//!         lib_name: "nv_clipboard_apple",
//!         frameworks: &["Foundation"],
//!         macos_frameworks: &["AppKit"],
//!         ios_frameworks: &["UIKit"],
//!     });
//!
//!     compile_win_core(&WinCoreConfig {
//!         source: "windows/clipboard.c",
//!         header: "include/nv/clipboard/windows/clipboard.h",
//!         include_dir: "include",
//!         extra_files: &[],
//!         extra_includes: &[],
//!         defines: &[],
//!         lib_name: "nv_clipboard_win",
//!         link_libs: &["user32"],
//!     });
//!
//!     compile_linux_pkg_core(&LinuxPkgCoreConfig {
//!         pkg: "gtk4",
//!         rustc_cfg: "nv_clipboard_gtk4",
//!         source: "linux/clipboard.c",
//!         header: "include/nv/clipboard/linux/clipboard.h",
//!         include_dir: "include",
//!         extra_files: &[],
//!         extra_includes: &[],
//!         defines: &[],
//!         lib_name: "nv_clipboard_linux",
//!     });
//! }
//! ```
//!
//! ## Key Types & Helpers
//!
//! - **Feature & rebuild plumbing**: [`native_feature_enabled`] gates native compilation behind
//!   an opt-in `native` Cargo feature; [`rerun_if_changed`] emits `cargo:rerun-if-changed`.
//! - **Core C runtime headers**: [`core_include_dir`] holds the portable C11 headers module cores
//!   share (`<nv/host/api.h>`, `<nv/host/xxh64.h>`, the generated `nv_abi` and `nv_wire_c11`
//!   headers); every compile helper adds it to the include path after the module's own directories.
//! - **Apple Objective-C cores**: [`AppleCoreConfig`], [`compile_apple_core`],
//!   [`apple_clang_rt_flavor`], and [`link_apple_clang_rt`] compile ARC Objective-C with strict
//!   warnings and link Apple `clang_rt` for `@available(...)`.
//! - **Windows C11 cores**: [`WinCoreConfig`] and [`compile_win_core`] compile C11 with MSVC
//!   (`/W4 /WX /utf-8`) or MinGW (`-Wall -Wextra -Werror`) and link Win32 import libraries.
//! - **Linux C cores**: [`LinuxCoreConfig`] + [`compile_linux_core`] for dependency-free cores,
//!   or [`LinuxPkgCoreConfig`] + [`compile_linux_pkg_core`] with [`probe_pkg_config`] and
//!   [`split_pkg_config_flags`] for `pkg-config`-probed libraries.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

use std::env;
use std::path::Path;
use std::process::Command;

/// Configuration for compiling an Apple Objective-C core (`.m`) on `macos` / `ios`.
///
/// Passed to [`compile_apple_core`].
///
/// # Examples
///
/// ```rust
/// use nativeview_module_build::AppleCoreConfig;
///
/// let cfg = AppleCoreConfig {
///     source: "apple/core.m",
///     header: "include/nv/example/apple/core.h",
///     include_dir: "include",
///     extra_files: &[],
///     extra_includes: &[],
///     defines: &[],
///     lib_name: "nv_example_apple",
///     frameworks: &["Foundation"],
///     macos_frameworks: &["AppKit"],
///     ios_frameworks: &["UIKit"],
/// };
/// assert_eq!(cfg.lib_name, "nv_example_apple");
/// ```
#[derive(Debug, Clone, Copy)]
pub struct AppleCoreConfig<'a> {
    /// Primary Objective-C source file (`.m`) relative to `CARGO_MANIFEST_DIR`.
    pub source: &'a str,
    /// Primary C/Objective-C header watched with `cargo:rerun-if-changed`.
    pub header: &'a str,
    /// Base include directory passed via `-I` (typically `"include"`).
    pub include_dir: &'a str,
    /// Additional `.m` or `.c` source files compiled into the same static archive.
    pub extra_files: &'a [&'a str],
    /// Additional include search paths passed to `cc::Build::include`.
    pub extra_includes: &'a [&'a Path],
    /// Preprocessor `(KEY, VALUE)` macro definitions passed to the compiler.
    pub defines: &'a [(&'a str, &'a str)],
    /// Output static library stem passed to `cc::Build::compile`.
    pub lib_name: &'a str,
    /// Apple frameworks linked on both macOS and iOS (e.g. `["Foundation"]`).
    pub frameworks: &'a [&'a str],
    /// Additional Apple frameworks linked only on `target_os = "macos"` (e.g. `["AppKit"]`).
    pub macos_frameworks: &'a [&'a str],
    /// Additional Apple frameworks linked only on `target_os = "ios"` (e.g. `["UIKit"]`).
    pub ios_frameworks: &'a [&'a str],
}

/// Configuration for compiling a Windows C core (`.c`) on `windows`.
///
/// Passed to [`compile_win_core`].
///
/// # Examples
///
/// ```rust
/// use nativeview_module_build::WinCoreConfig;
///
/// let cfg = WinCoreConfig {
///     source: "windows/core.c",
///     header: "include/nv/example/windows/core.h",
///     include_dir: "include",
///     extra_files: &[],
///     extra_includes: &[],
///     defines: &[],
///     lib_name: "nv_example_win",
///     link_libs: &["user32"],
/// };
/// assert_eq!(cfg.link_libs, &["user32"]);
/// ```
#[derive(Debug, Clone, Copy)]
pub struct WinCoreConfig<'a> {
    /// Primary C11 source file (`.c`) relative to `CARGO_MANIFEST_DIR`.
    pub source: &'a str,
    /// Primary C header watched with `cargo:rerun-if-changed`.
    pub header: &'a str,
    /// Base include directory passed via `-I` / `/I` (typically `"include"`).
    pub include_dir: &'a str,
    /// Additional `.c` source files compiled into the same static archive.
    pub extra_files: &'a [&'a str],
    /// Additional include search paths passed to `cc::Build::include`.
    pub extra_includes: &'a [&'a Path],
    /// Preprocessor `(KEY, VALUE)` macro definitions passed to the compiler.
    pub defines: &'a [(&'a str, &'a str)],
    /// Output static library stem passed to `cc::Build::compile`.
    pub lib_name: &'a str,
    /// Windows system import libraries emitted via `cargo:rustc-link-lib` (e.g. `["user32"]`).
    pub link_libs: &'a [&'a str],
}

/// Configuration for compiling a plain Linux C core (`.c`, no `pkg-config`) on `linux`.
///
/// Passed to [`compile_linux_core`].
///
/// # Examples
///
/// ```rust
/// use nativeview_module_build::LinuxCoreConfig;
///
/// let cfg = LinuxCoreConfig {
///     source: "linux/core.c",
///     header: "include/nv/example/linux/core.h",
///     include_dir: "include",
///     extra_files: &[],
///     extra_includes: &[],
///     defines: &[],
///     lib_name: "nv_example_linux",
/// };
/// assert_eq!(cfg.lib_name, "nv_example_linux");
/// ```
#[derive(Debug, Clone, Copy)]
pub struct LinuxCoreConfig<'a> {
    /// Primary C source file (`.c`) relative to `CARGO_MANIFEST_DIR`.
    pub source: &'a str,
    /// Primary C header watched with `cargo:rerun-if-changed`.
    pub header: &'a str,
    /// Base include directory passed via `-I` (typically `"include"`).
    pub include_dir: &'a str,
    /// Additional `.c` source files compiled into the same static archive.
    pub extra_files: &'a [&'a str],
    /// Additional include search paths passed to `cc::Build::include`.
    pub extra_includes: &'a [&'a Path],
    /// Preprocessor `(KEY, VALUE)` macro definitions passed to the compiler.
    pub defines: &'a [(&'a str, &'a str)],
    /// Output static library stem passed to `cc::Build::compile`.
    pub lib_name: &'a str,
}

/// Configuration for compiling a `pkg-config`-probed Linux C core (`.c`) on native `linux` builds.
///
/// Passed to [`compile_linux_pkg_core`].
///
/// # Examples
///
/// ```rust
/// use nativeview_module_build::LinuxPkgCoreConfig;
///
/// let cfg = LinuxPkgCoreConfig {
///     pkg: "gtk4",
///     rustc_cfg: "nv_example_gtk4",
///     source: "linux/core.c",
///     header: "include/nv/example/linux/core.h",
///     include_dir: "include",
///     extra_files: &[],
///     extra_includes: &[],
///     defines: &[],
///     lib_name: "nv_example_linux",
/// };
/// assert_eq!(cfg.pkg, "gtk4");
/// ```
#[derive(Debug, Clone, Copy)]
pub struct LinuxPkgCoreConfig<'a> {
    /// `pkg-config` package name to query (e.g. `"gtk4"` or `"libpulse"`).
    pub pkg: &'a str,
    /// Custom `cfg(...)` flag name emitted via `cargo:rustc-check-cfg` and `cargo:rustc-cfg`.
    pub rustc_cfg: &'a str,
    /// Primary C source file (`.c`) relative to `CARGO_MANIFEST_DIR`.
    pub source: &'a str,
    /// Primary C header watched with `cargo:rerun-if-changed`.
    pub header: &'a str,
    /// Base include directory passed via `-I` (typically `"include"`).
    pub include_dir: &'a str,
    /// Additional `.c` source files compiled into the same static archive.
    pub extra_files: &'a [&'a str],
    /// Additional include search paths passed to `cc::Build::include`.
    pub extra_includes: &'a [&'a Path],
    /// Preprocessor `(KEY, VALUE)` macro definitions passed to the compiler.
    pub defines: &'a [(&'a str, &'a str)],
    /// Output static library stem passed to `cc::Build::compile`.
    pub lib_name: &'a str,
}

/// Emits `cargo:rerun-if-env-changed=CARGO_FEATURE_NATIVE` and returns `true` iff the crate's
/// opt-in `native` Cargo feature is enabled.
///
/// Pure-spec clients and dynamically loaded app dylibs leave `native` disabled so they skip all
/// C/ObjC compilation, header watches, and OS framework links.
///
/// # Examples
///
/// ```rust
/// use nativeview_module_build::native_feature_enabled;
///
/// // Outside a `build.rs` with `features = ["native"]`, this returns `false`.
/// let _enabled: bool = native_feature_enabled();
/// ```
#[must_use]
pub fn native_feature_enabled() -> bool {
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_NATIVE");
    env::var_os("CARGO_FEATURE_NATIVE").is_some()
}

/// Emits `cargo:rerun-if-changed=<path>` for every path in `paths`.
///
/// # Examples
///
/// ```rust
/// use nativeview_module_build::rerun_if_changed;
///
/// rerun_if_changed(&["apple/core.m", "include/nv/example/apple/core.h"]);
/// ```
pub fn rerun_if_changed(paths: &[&str]) {
    for &path in paths {
        println!("cargo:rerun-if-changed={path}");
    }
}

/// Splits whitespace-delimited `pkg-config` stdout text into individual flag tokens.
///
/// # Examples
///
/// ```rust
/// use nativeview_module_build::split_pkg_config_flags;
///
/// let flags = split_pkg_config_flags("-I/usr/include/gtk-4.0  -DG_LOG_DOMAIN=nv\n");
/// assert_eq!(flags, vec!["-I/usr/include/gtk-4.0", "-DG_LOG_DOMAIN=nv"]);
/// ```
#[must_use]
pub fn split_pkg_config_flags(raw: &str) -> Vec<String> {
    raw.split_whitespace().map(str::to_owned).collect()
}

/// Queries `pkg-config --cflags` and `--libs` for `pkg` when building native OS module cores in
/// `build.rs`. Returns `None` if `pkg-config` or the package is absent.
///
/// # Examples
///
/// ```rust
/// use nativeview_module_build::probe_pkg_config;
///
/// // Returns `None` cleanly when a package does not exist on the host.
/// assert!(probe_pkg_config("__nonexistent_nativeview_pkg__").is_none());
/// ```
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

/// The `include/` directory of the portable C11 core runtime headers every module OS core may
/// include: `<nv/host/api.h>`, `<nv/host/xxh64.h>`, `<nv/generated/nv_abi.generated.h>`,
/// `<nv/generated/nv_wire_c11.generated.h>`, and the headers they include. The compile helpers
/// already pass it to the compiler (after the module's own include directories); it ships with
/// this crate, so a module never reaches outside its own crate root for them.
///
/// # Examples
///
/// ```rust
/// use nativeview_module_build::core_include_dir;
///
/// assert!(core_include_dir().ends_with("include"));
/// ```
#[must_use]
pub fn core_include_dir() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/include"))
}

/// A `cc::Build` seeded with the source files, include directories (the module's, then
/// [`core_include_dir`]), and macro definitions every OS core shares; emits their rebuild watches.
fn core_build(
    source: &str,
    header: &str,
    include_dir: &str,
    extra_files: &[&str],
    extra_includes: &[&Path],
    defines: &[(&str, &str)],
) -> cc::Build {
    rerun_if_changed(&[source, header]);
    rerun_if_changed(extra_files);
    let mut build = cc::Build::new();
    build.file(source).include(include_dir);
    build.files(extra_files);
    for &dir in extra_includes {
        build.include(dir);
    }
    build.include(core_include_dir());
    for &(k, v) in defines {
        build.define(k, v);
    }
    build
}

/// Compiles an Apple Objective-C core (`.m`) when `CARGO_CFG_TARGET_OS` is `"macos"` or `"ios"`.
///
/// Emits `cargo:rerun-if-changed`, compiles with `-fobjc-arc -Wall -Wextra -Werror`, and emits
/// `cargo:rustc-link-lib=framework=...` directives for shared and OS-specific frameworks.
///
/// # Examples
///
/// ```rust,no_run
/// use nativeview_module_build::{AppleCoreConfig, compile_apple_core};
///
/// compile_apple_core(&AppleCoreConfig {
///     source: "apple/core.m",
///     header: "include/nv/example/apple/core.h",
///     include_dir: "include",
///     extra_files: &[],
///     extra_includes: &[],
///     defines: &[],
///     lib_name: "nv_example_apple",
///     frameworks: &["Foundation"],
///     macos_frameworks: &["AppKit"],
///     ios_frameworks: &["UIKit"],
/// });
/// ```
pub fn compile_apple_core(cfg: &AppleCoreConfig<'_>) -> bool {
    let os = target_os();
    if os != "macos" && os != "ios" {
        return false;
    }
    let mut build = core_build(
        cfg.source,
        cfg.header,
        cfg.include_dir,
        cfg.extra_files,
        cfg.extra_includes,
        cfg.defines,
    );
    build
        .flag("-fobjc-arc")
        .flag("-Wall")
        .flag("-Wextra")
        .flag("-Werror");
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
///
/// # Examples
///
/// ```rust
/// use nativeview_module_build::apple_clang_rt_flavor;
///
/// assert_eq!(apple_clang_rt_flavor("macos", ""), Some("osx"));
/// assert_eq!(apple_clang_rt_flavor("ios", "sim"), Some("iossim"));
/// assert_eq!(apple_clang_rt_flavor("ios", ""), Some("ios"));
/// assert_eq!(apple_clang_rt_flavor("linux", ""), None);
/// ```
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
    let mut build = core_build(
        cfg.source,
        cfg.header,
        cfg.include_dir,
        cfg.extra_files,
        cfg.extra_includes,
        cfg.defines,
    );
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
    let mut build = core_build(
        cfg.source,
        cfg.header,
        cfg.include_dir,
        cfg.extra_files,
        cfg.extra_includes,
        cfg.defines,
    );
    build.flag("-Wall").flag("-Wextra").flag("-Werror");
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
    let mut build = core_build(
        cfg.source,
        cfg.header,
        cfg.include_dir,
        cfg.extra_files,
        cfg.extra_includes,
        cfg.defines,
    );
    build.flag("-Wall").flag("-Wextra").flag("-Werror");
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
