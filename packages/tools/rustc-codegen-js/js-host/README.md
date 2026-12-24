# `nativeview-js-host`

JavaScript engine data structures exposed as Rust types for programs compiled by `rustc_codegen_js`.

Hands the host JS engine's native `Map` and string interning to Rust code as `collections::HashMap` and `collections::HashSet` without pulling in `hashbrown`.

Used by the `rustc-codegen-js` sysroot and runtime integration tests.

## Capabilities

- Zero-`hashbrown` `HashMap` and `HashSet` backed by JS `Map`.
- Intended only for `rustc_codegen_js` targets.
