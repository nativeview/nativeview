<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-text-input-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-text-input-web.svg)](https://crates.io/crates/nativeview-text-input-web)
[![docs.rs](https://docs.rs/nativeview-text-input-web/badge.svg)](https://docs.rs/nativeview-text-input-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-text-input-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/text-input/web)

Web DOM & SSR [`WebTableSystem`](https://docs.rs/nativeview-text-input-web/latest/nativeview_text_input_web/?search=WebTableSystem) leaf adapter for `nv.text_input` ([`TextInputWebSystem`](https://docs.rs/nativeview-text-input-web/latest/nativeview_text_input_web/?search=TextInputWebSystem)).

Registering [`TextInputWebSystem::new`](https://docs.rs/nativeview-text-input-web/latest/nativeview_text_input_web/?search=TextInputWebSystem%3A%3Anew) onto a [`WebTableRegistry`](https://docs.rs/nativeview-backend-web/latest/nativeview_backend_web/?search=WebTableRegistry)
or [`WebBackend`](https://docs.rs/nativeview-backend-web/latest/nativeview_backend_web/?search=WebBackend) provides `<input>` / `<textarea>` tag resolution,
SSR attributes & `<textarea>` value text, live `wasm32` DOM sync with echo suppression, lazy
`input`/`composition*`/`submit`/`Enter` listeners, and 3-way SSR hydration reconciliation.

- **Formatted text** ([`rich`](https://docs.rs/nativeview-text-input-web/latest/nativeview_text_input_web/?search=rich)): a field that may carry spans is an element edited in place, with
  its real bold, italic, and monospace letters.
- **Tag & SSR emission**: resolves `<input>` / `<textarea>` tags, emits HTML attributes (`type`,
  `placeholder`, `value`, `inputmode`, `autocomplete`, `readonly`, `disabled`), and writes escaped
  `<textarea>` content during SSR.
- **Live DOM & hydration**: synchronizes controlled values without echoing them back to Rust
  ([`sync::InputSyncTracker`](https://docs.rs/nativeview-text-input-web/latest/nativeview_text_input_web/?search=sync%3A%3AInputSyncTracker)), holds back CJK/IME composition updates until the composition ends
  ([`sync::ImeCompositionGuard`](https://docs.rs/nativeview-text-input-web/latest/nativeview_text_input_web/?search=sync%3A%3AImeCompositionGuard)), and reconciles SSR markup with the live DOM on hydration.

## Registration

```rust
let mut web = nativeview_backend_web::WebBackend::new();
web.register_table_system(nativeview_text_input_web::TextInputWebSystem::new());
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
