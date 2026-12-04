# `nativeview-hybrid-macros`

Procedural macro crate providing `#[nativeview_hybrid_spec(namespace = "...")]` for inline Direct-FFI / Hybrid FFI specification modules.

## Usage

Annotate an inline Rust module with `#[nativeview_hybrid_spec(namespace = "...")]` and declare `#[nv_hybrid_enum]`, `#[nv_hybrid_struct]`, and `#[nv_hybrid_module]` items inside it. The attribute expands the module in-place using the exact same `nativeview-hybrid-spec` Rust emitter that `nv codegen hybrid --target rust` invokes, eliminating per-module `build.rs` scripts and `OUT_DIR` `include!` files.

## Dependency & IDE Invariants

- Depends strictly on `nativeview-hybrid-spec`, `proc-macro2`, and `syn`, keeping `nativeview-abi` and `nativeview-abi-macros` 100% `syn`-free.
- Re-spans every generated token to `proc_macro::Span::call_site()` so `rust-analyzer` never panics on `codeLens/resolve` (`docs/UPSTREAM.md`, `rust-analyzer#22482`).
