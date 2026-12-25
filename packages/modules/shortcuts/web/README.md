<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-shortcuts-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-shortcuts-web.svg)](https://crates.io/crates/nativeview-shortcuts-web)
[![docs.rs](https://docs.rs/nativeview-shortcuts-web/badge.svg)](https://docs.rs/nativeview-shortcuts-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-shortcuts-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/shortcuts/web)

Web adapter for `nativeview-shortcuts`: syncs committed `nv.shortcuts` rows via [`WebTableSystem`](https://docs.rs/nativeview-shortcuts-web/latest/nativeview_shortcuts_web/?search=WebTableSystem)
and sets [`WebKeyContext::prevent_default`](https://docs.rs/nativeview-shortcuts-web/latest/nativeview_shortcuts_web/?search=WebKeyContext%3A%3Aprevent_default) via an [`InputInterceptor`](https://docs.rs/nativeview-shortcuts-web/latest/nativeview_shortcuts_web/?search=InputInterceptor) so matching shortcuts
suppress browser defaults synchronously while still dispatching `KeyDown` to the app.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
