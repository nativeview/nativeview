<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-module-build`

[![crates.io](https://img.shields.io/crates/v/nativeview-module-build.svg)](https://crates.io/crates/nativeview-module-build)
[![docs.rs](https://docs.rs/nativeview-module-build/badge.svg)](https://docs.rs/nativeview-module-build)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-module-build) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/tools/module-build)

Shared `build.rs` helpers for compiling Native View Engine OS capability cores.

Capability modules under `packages/modules/*` — and third-party modules scaffolded with
`nv new module` — share one tiny, dependency-light compilation pipeline for Objective-C
(`.m` on macOS / iOS), Win32 C (`.c` on Windows), and plain or `pkg-config`-probed Linux C
cores, with the core C runtime headers they include.

Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
crate (with `features = ["codegen"]` if re-exporting authoring tools); use
`nativeview-module-build` directly in `[build-dependencies]` of a capability module crate.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-platform-host-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-platform-host-light.svg">
  <img alt="Module Platform Host Pipeline" src="https://nativeview.org/assets/docs/module-platform-host-light.svg">
</picture>

## Quick Start

Add `nativeview-module-build` as a build dependency:

```toml
[build-dependencies]
nativeview-module-build = "0.1"
```

Then drive your Apple, Windows, and Linux C/Objective-C cores from `build.rs`:

```rust
use nativeview_module_build::{
    AppleCoreConfig, LinuxPkgCoreConfig, WinCoreConfig,
    compile_apple_core, compile_linux_pkg_core, compile_win_core,
    native_feature_enabled,
};

fn main() {
    if !native_feature_enabled() {
        return;
    }

    compile_apple_core(&AppleCoreConfig {
        source: "apple/clipboard.m",
        header: "include/nv/clipboard/apple/clipboard.h",
        include_dir: "include",
        extra_files: &[],
        extra_includes: &[],
        defines: &[],
        lib_name: "nv_clipboard_apple",
        frameworks: &["Foundation"],
        macos_frameworks: &["AppKit"],
        ios_frameworks: &["UIKit"],
    });

    compile_win_core(&WinCoreConfig {
        source: "windows/clipboard.c",
        header: "include/nv/clipboard/windows/clipboard.h",
        include_dir: "include",
        extra_files: &[],
        extra_includes: &[],
        defines: &[],
        lib_name: "nv_clipboard_win",
        link_libs: &["user32"],
    });

    compile_linux_pkg_core(&LinuxPkgCoreConfig {
        pkg: "gtk4",
        rustc_cfg: "nv_clipboard_gtk4",
        source: "linux/clipboard.c",
        header: "include/nv/clipboard/linux/clipboard.h",
        include_dir: "include",
        extra_files: &[],
        extra_includes: &[],
        defines: &[],
        lib_name: "nv_clipboard_linux",
    });
}
```

## Key Types & Helpers

- **Feature & rebuild plumbing**: [`native_feature_enabled`](https://docs.rs/nativeview-module-build/latest/nativeview_module_build/?search=native_feature_enabled) gates native compilation behind
  an opt-in `native` Cargo feature; [`rerun_if_changed`](https://docs.rs/nativeview-module-build/latest/nativeview_module_build/?search=rerun_if_changed) emits `cargo:rerun-if-changed`.
- **Core C runtime headers**: [`core_include_dir`](https://docs.rs/nativeview-module-build/latest/nativeview_module_build/?search=core_include_dir) holds the portable C11 headers module cores
  share (`<nv/host/api.h>`, `<nv/host/xxh64.h>`, the generated `nv_abi` and `nv_wire_c11`
  headers). A checkout and a Cargo `git` dependency need no codegen step for them; every compile
  helper adds the directory to the include path after the module's own directories.
- **Generated headers**: [`require_headers`](https://docs.rs/nativeview-module-build/latest/nativeview_module_build/?search=require_headers) watches the headers a core needs and fails with
  the `cargo xtask codegen abi` hint ([`MissingHeader`](https://docs.rs/nativeview-module-build/latest/nativeview_module_build/?search=MissingHeader)) when a gitignored one is not generated yet.
- **Apple Objective-C cores**: [`AppleCoreConfig`](https://docs.rs/nativeview-module-build/latest/nativeview_module_build/?search=AppleCoreConfig), [`compile_apple_core`](https://docs.rs/nativeview-module-build/latest/nativeview_module_build/?search=compile_apple_core),
  [`apple_clang_rt_flavor`](https://docs.rs/nativeview-module-build/latest/nativeview_module_build/?search=apple_clang_rt_flavor), and [`link_apple_clang_rt`](https://docs.rs/nativeview-module-build/latest/nativeview_module_build/?search=link_apple_clang_rt) compile ARC Objective-C with strict
  warnings and link Apple `clang_rt` for `@available(...)`.
- **Windows C11 cores**: [`WinCoreConfig`](https://docs.rs/nativeview-module-build/latest/nativeview_module_build/?search=WinCoreConfig) and [`compile_win_core`](https://docs.rs/nativeview-module-build/latest/nativeview_module_build/?search=compile_win_core) compile C11 with MSVC
  (`/W4 /WX /utf-8`) or MinGW (`-Wall -Wextra -Werror`) and link Win32 import libraries.
- **Linux C cores**: [`LinuxCoreConfig`](https://docs.rs/nativeview-module-build/latest/nativeview_module_build/?search=LinuxCoreConfig) + [`compile_linux_core`](https://docs.rs/nativeview-module-build/latest/nativeview_module_build/?search=compile_linux_core) for dependency-free cores,
  or [`LinuxPkgCoreConfig`](https://docs.rs/nativeview-module-build/latest/nativeview_module_build/?search=LinuxPkgCoreConfig) + [`compile_linux_pkg_core`](https://docs.rs/nativeview-module-build/latest/nativeview_module_build/?search=compile_linux_pkg_core) with [`probe_pkg_config`](https://docs.rs/nativeview-module-build/latest/nativeview_module_build/?search=probe_pkg_config) and
  [`split_pkg_config_flags`](https://docs.rs/nativeview-module-build/latest/nativeview_module_build/?search=split_pkg_config_flags) for `pkg-config`-probed libraries.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
