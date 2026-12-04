# `nativeview-app-scene-web`

Browser (`wasm32`) and SSR/headless leaf for `nativeview-app-scene` (`NV_MOD_APP_SCENE_SERVICE_ID = 0x001A`, `SLOT_APP_SCENE = 9`).

## Capability Detection

- **Browser Extension (`chrome.action` / `browser.action` / popup context)**:
  - `supports_anchored_flyout = true`, `supports_status_item_anchor = true`, `supports_app_badge = true`.
  - `set_app_badge` forwards to `chrome.action.setBadgeText` (or `browser.action.setBadgeText`).
  - Intrinsic popup sizing clamps root dimensions to the browser `800×600` extension popup ceiling.
- **Document Picture-in-Picture (`window.documentPictureInPicture`)**:
  - `supports_pip = true` only when `window.documentPictureInPicture.requestWindow` is present; returns `ServiceError::Unsupported` otherwise.
- **Standard Web / PWA**:
  - `supports_accessory_mode = false`, `supports_status_item_anchor = false`, `supports_multi_surface = true` (`window.open` with explicit popup-blocker error reporting), `supports_anchored_flyout = true` (in-document DOM `[popover]` / `DocumentHost`), `supports_app_badge` via `navigator.setAppBadge` / `clearAppBadge`, and `list_displays` from `window.screen` + `visualViewport` + `devicePixelRatio`.
- **SSR / headless non-`wasm32`**:
  - Zero panics, all-`false` capabilities, and `ServiceError::Unsupported` on browser-backed operations.
