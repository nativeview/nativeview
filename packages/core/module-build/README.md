# `nve-module-build`

Zero-dependency `build.rs` helper crate for NVE native OS capability modules (`packages/modules/*`).

## Purpose

Capability modules generate their Rust Direct-FFI bindings via the `#[nve_hybrid_spec]` proc-macro
(`nve-hybrid-macros`) and therefore have zero dependency on `nve-codegen` (or `askama`). Native
Linux `build.rs` scripts that compile C cores against `gio-2.0` use `probe_pkg_config` from this
crate instead of pulling in `nve-codegen`.

## Public API

- `probe_pkg_config(pkg: &str) -> Option<(Vec<String>, Vec<String>)>`: queries `pkg-config --cflags`
  and `pkg-config --libs` for `pkg`, returning `None` when `pkg-config` or the package is absent.
- `split_pkg_config_flags(raw: &str) -> Vec<String>`: splits whitespace-delimited `pkg-config` output
  into individual compiler/linker flag tokens.

## Verification

```bash
cargo test -p nve-module-build
```
