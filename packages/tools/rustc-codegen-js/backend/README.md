# `nativeview-rustc-codegen-js`

Out-of-tree `rustc` codegen backend (`rustc_codegen_js`) that lowers monomorphized MIR to JavaScript.

Builds as a `dylib` exposing `__rustc_codegen_backend` for use with `rustc -Zcodegen-backend=<path>`, delegating monomorphization and partitioning to `rustc_codegen_ssa::base::codegen_crate`.

See `packages/tools/rustc-codegen-js/README.md` for architecture, runtime shim assembly, and test scripts.

## Modules

- `ir/` and `lower/`: MIR extraction, memory layout lowering, and CFG structuring via `nativeview-structurizer`.
- `body/`: JavaScript module and function body emission.
