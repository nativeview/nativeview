# `nve-hybrid-spec`

Lean specification library for NVE Direct-FFI / Hybrid FFI modules and views.

## Scope

- **`schema`**: Intermediate representation (`HybridFileSpec`, `HybridModuleSpec`, `HybridViewSpec`, `HybridStructSpec`, `HybridEnumSpec`, `HybridType`), deterministic XXH64 schema hashing, interface ID derivation, and semantic validation.
- **`model`**: Shared Direct-First and `#[batchable]` command-buffer lowering (`direct_model`, `batch_model`) consumed by both Rust and foreign-host emitters.
- **`frontend`**: `syn` 2 parser supporting inline `#[nve_hybrid_spec(namespace = "...")] pub mod <name> { ... }` modules (`parse_hybrid_mod`) as well as file/source parsing (`parse_hybrid_rust_spec`, `parse_hybrid_rust_spec_file`).
- **`rust_emit`**: Rust bindings emitter (`generate_hybrid_rust`, `generate_hybrid_rust_body`, `wrap_rust_module`) shared verbatim by `nve-hybrid-macros` and `nve-codegen`.
- **`naming` & `writer`**: Cross-language identifier escaping/casing utilities and the infallible `CodeWriter` buffer.

## Dependency Invariant

Depends strictly on `nve-hash`, `proc-macro2`, and `syn` (zero `askama`, `toml`, `serde`, `nve-abi`, or `nve-codec`) so Rust module proc-macro builds compile in parallel with `nve-abi` and `nve-codec`.
