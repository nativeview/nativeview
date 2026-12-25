<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-app-scene-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-app-scene-web.svg)](https://crates.io/crates/nativeview-app-scene-web)
[![docs.rs](https://docs.rs/nativeview-app-scene-web/badge.svg)](https://docs.rs/nativeview-app-scene-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-app-scene-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/app-scene/web)

Browser (`wasm32`) and SSR/headless leaf for `nativeview-app-scene`
(`NV_MOD_APP_SCENE_SERVICE_ID = 0x001A`, `SLOT_APP_SCENE = 9`).

[`WebAppScene`](https://docs.rs/nativeview-app-scene-web/latest/nativeview_app_scene_web/?search=WebAppScene) runs the platform-neutral surface state machine (`WindowManager`, singletons,
toggle debounce, flyout placement, extension popup clamping, shared `validate_*` contract) in
Rust and realizes surfaces through a browser host implementing the spec's own
`spec::AppSceneBackend`: on `wasm32` the generated `export_app_scene_web_host!` binding
(ADR-018) over `js/host.js` (`window.open`, Document PiP, DOM `[popover]`, extension popup
document, badges, `window.screen`), elsewhere [`HeadlessBrowser`](https://docs.rs/nativeview-app-scene-web/latest/nativeview_app_scene_web/?search=HeadlessBrowser) (all-`false`, `Unsupported`).

The browser host names the surfaces it realizes (`openSurface` returns the id) and reports
browser-side closes through its `surfaceLifecycle` event into [`WebAppScene::browser_event_sink`](https://docs.rs/nativeview-app-scene-web/latest/nativeview_app_scene_web/?search=WebAppScene%3A%3Abrowser_event_sink),
which routes them back to the owning scene.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
