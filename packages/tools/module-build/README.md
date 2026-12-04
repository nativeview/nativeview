# `nativeview-module-build`

Lean `build.rs` helper crate (`cc`-only dependency) for NV native OS capability modules
(`packages/modules/*`).

## Purpose

Capability modules generate their Rust Direct-FFI bindings via the `#[nativeview_hybrid_spec]` proc-macro
(`nativeview-hybrid-macros`) and therefore have zero dependency on `nativeview-codegen` (or `askama`). Native
OS module `build.rs` scripts use `nativeview-module-build` to compile Apple Objective-C, Windows Win32 C,
and Linux C / `pkg-config` cores declaratively without duplicating `cc::Build` boilerplate.

## Public API

- `compile_apple_core(&AppleCoreConfig)`: compiles Objective-C `.m` cores on `macos`/`ios` with
  `-fobjc-arc -Wall -Wextra -Werror`, defines, extra includes/files, and framework links.
- `compile_win_core(&WinCoreConfig)`: compiles Win32 `.c` cores on `windows` with MSVC
  `/W4 /WX /utf-8` or GNU `-Wall -Wextra -Werror`, defines, and `rustc-link-lib` directives.
- `compile_linux_core(&LinuxCoreConfig)`: compiles plain Linux `.c` cores on `linux`.
- `compile_linux_pkg_core(&LinuxPkgCoreConfig)`: emits `rustc-check-cfg`, probes `pkg-config` on
  native `linux` (`HOST == TARGET`), applies `-I`/`-D` cflags and `-l`/`-L` libs, and sets `rustc-cfg`.
- `rerun_if_changed(paths: &[&str])`: emits `cargo:rerun-if-changed` directives.
- `probe_pkg_config(pkg: &str) -> Option<(Vec<String>, Vec<String>)>`: queries `pkg-config --cflags`
  and `pkg-config --libs` for `pkg`, returning `None` when `pkg-config` or the package is absent.
- `split_pkg_config_flags(raw: &str) -> Vec<String>`: splits whitespace-delimited `pkg-config` output
  into individual compiler/linker flag tokens.

## Verification

```bash
cargo test -p nativeview-module-build
```
