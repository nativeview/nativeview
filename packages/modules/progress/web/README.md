<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-progress-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-progress-web.svg)](https://crates.io/crates/nativeview-progress-web)
[![docs.rs](https://docs.rs/nativeview-progress-web/badge.svg)](https://docs.rs/nativeview-progress-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-progress-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/progress/web)

Web DOM & SSR adapter for `nativeview-progress` (`WebTableSystem`).

For standalone `nv.progress` nodes (`!has_visual_children`), renders a native `<progress>`
element with `max` / `value` (omitting `value` for native indeterminate animation), timer
interval sync, `@layer nv-base` default styling strictly below user `TypedStyle` (`@layer nv-s`),
and `--nv-progress-tint` / `accent-color` class rules that diff cleanly across dark/light SSR
polarities. Defers tag and base styling when visual children exist.

For deterministic SSR output and tests, register
[`ProgressWebSystem::with_fixed_now`](https://docs.rs/nativeview-progress-web/latest/nativeview_progress_web/?search=ProgressWebSystem%3A%3Awith_fixed_now) instead, which pins the clock timer-interval rows read.

## Registration

```rust
let mut web = nativeview_backend_web::WebBackend::new();
nativeview_progress_web::register(web.table_registry_mut());
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
