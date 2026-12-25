<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-style-lower`

[![crates.io](https://img.shields.io/crates/v/nativeview-style-lower.svg)](https://crates.io/crates/nativeview-style-lower)
[![docs.rs](https://docs.rs/nativeview-style-lower/badge.svg)](https://docs.rs/nativeview-style-lower)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-style-lower) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/style-lower)

Turns utility classes into the Rust code that sets them: calls of `TypedStyle` builders.

`tw!`, `class: ".."` and `recipe!` put this code into the app. Tools use the same translation for
an app that runs already, so a class that is edited means what it will mean after the next build.

```rust
let lit = syn::parse_str("\"hover:p-4\"").unwrap();
let code = nativeview_style_lower::compile_tw_lit(&lit, false).unwrap().to_string();
assert!(code.contains("when_with") && code.contains("padding"), "{code}");
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
