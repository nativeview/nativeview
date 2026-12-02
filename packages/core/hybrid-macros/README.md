# `nve-hybrid-macros`

Procedural macro crate providing `#[nve_hybrid_spec(namespace = "...")]` for inline Direct-FFI / Hybrid FFI specification modules.

## Usage

Annotate an inline Rust module with `#[nve_hybrid_spec(namespace = "...")]` and declare `#[nve_hybrid_enum]`, `#[nve_hybrid_struct]`, and `#[nve_hybrid_module]` items inside it. The attribute expands the module in-place using the exact same `nve-hybrid-spec` Rust emitter that `nve codegen hybrid --target rust` invokes, eliminating per-module `build.rs` scripts and `OUT_DIR` `include!` files.

## Dependency & IDE Invariants

- Depends strictly on `nve-hybrid-spec`, `proc-macro2`, and `syn`, keeping `nve-abi` and `nve-abi-macros` 100% `syn`-free.
- Re-spans every generated token to `proc_macro::Span::call_site()` so `rust-analyzer` never panics on `codeLens/resolve` (`docs/UPSTREAM.md`, `rust-analyzer#22482`).
