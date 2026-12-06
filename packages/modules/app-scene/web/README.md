# `nativeview-app-scene-web`

Browser (`wasm32`) and SSR/headless leaf for `nativeview-app-scene` (`NV_MOD_APP_SCENE_SERVICE_ID = 0x001A`, `SLOT_APP_SCENE = 9`).

## Layers

- **`WebAppScene`** (Rust, every target): the surface state machine (`WindowManager`, singletons, close veto, toggle debounce, flyout placement, `800×600` extension popup clamping) behind the shared `validate_*` contract. It drives a browser realization implementing the spec's own `spec::AppSceneBackend`.
- **Browser realization** (`wasm32`): the generated `export_app_scene_web_host!` binding (ADR-018) over the `// @ts-check` host [`js/host.js`](js/host.js), installed once per wasm instance when the first `WebAppScene` is built. The host names the surfaces it realizes and reports browser-side closes (`beforeunload`, PiP `pagehide` / rejected `requestWindow`, popover light dismiss) through `surfaceLifecycle`, which `WebAppScene::browser_event_sink` routes to the owning scene.
- **`HeadlessBrowser`** (SSR, native tests, `WebAppScene::headless`): all-`false` capabilities, `Unsupported`, zero panics.

## Capability Detection (in `js/host.js`)

- **Browser Extension (`chrome.action` / `browser.action` / popup context)**: anchored flyouts, status-item anchor and badge (`action.setBadgeText`); a status-item flyout is the popup document itself, resized to its clamped bounds.
- **Document Picture-in-Picture**: `supports_pip` only when `window.documentPictureInPicture.requestWindow` exists; `Unsupported` otherwise.
- **Standard Web / PWA**: no accessory presence, no status-item anchor, `window.open` windows (`PermissionDenied` when the popup blocker refuses), DOM `[popover]` flyouts, `navigator.setAppBadge` / `clearAppBadge` (numeric when the label is an integer up to `Number.MAX_SAFE_INTEGER`), and `list_displays` from `visualViewport`, else the available screen area.
