<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-tv-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-tv-web.svg)](https://crates.io/crates/nativeview-tv-web)
[![docs.rs](https://docs.rs/nativeview-tv-web/badge.svg)](https://docs.rs/nativeview-tv-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-tv-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/tv/web)

Web TV D-Pad / remote / gamepad controller for `nativeview-backend-web` (`nativeview-tv-web`).

[`WebTvController::install`](https://docs.rs/nativeview-tv-web/latest/nativeview_tv_web/?search=WebTvController%3A%3Ainstall) registers the controller on a [`WebBackend`](https://docs.rs/nativeview-tv-web/latest/nativeview_tv_web/?search=WebBackend) as a key
interceptor and a key default action (`nativeview_engine::ext::input`). Each TV key is normalized
by [`nativeview_tv::map_web_tv_key`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=map_web_tv_key); directional keys collect `[data-nv-id]` focusable rects just
in time (no per-frame DOM polling), move spatial focus, focus + scroll the target into view,
and `preventDefault()`. Other actions go to the app's [`TvActionHandler`](https://docs.rs/nativeview-tv-web/latest/nativeview_tv_web/?search=TvActionHandler); an unhandled
Select activates the focused element. Back runs after the app's `KeyDown` and only when the
app did not consume it (HTML CloseWatcher order): it dismisses the topmost open overlay
first. Every Back key is a close request ([`WebKeyContext::close_request`](https://docs.rs/nativeview-tv-web/latest/nativeview_tv_web/?search=WebKeyContext%3A%3Aclose_request)): one the app
consumed suppresses the browser default (history navigation), like `Escape`. A gamepad's `B`
takes the same path as a synthetic `KeyDown("GoBack")`
([`WebTvController::press_back_button`](https://docs.rs/nativeview-tv-web/latest/nativeview_tv_web/?search=WebTvController%3A%3Apress_back_button)).

DOM attributes understood on `wasm32` (all inside the surface's mount root):
- `data-nv-focus-group="<name>"` on a container: per-group focus memory (shelves, rails).
- `data-nv-next-{up,down,left,right}="<element id>"` on a focusable: explicit neighbor.
- Focus traps confine navigation: a modal `<dialog>` (`:modal`, or open with
  `aria-modal="true"`), an ARIA modal (`role="dialog"` / `"alertdialog"` with
  `aria-modal="true"`), or `[data-nv-focus-trap]`. The trap holding DOM focus wins, then a
  top-layer modal, then the last in document order; hidden / inert / `visibility: hidden`
  traps never count. A foreign modal outside the surface keeps the browser's own keyboard
  handling (its keys never reach this surface).
- `[inert]`, `[hidden]`, `aria-disabled="true"`, `:disabled`, `visibility: hidden`, and
  unrendered elements are neither navigated to nor activated.
- Keyboard arrows a focused widget owns reach it ([`nativeview_backend_web::ArrowAxes`](https://docs.rs/nativeview-backend-web/latest/nativeview_backend_web/?search=ArrowAxes)):
  tablists, sliders, list boxes, grids, radio groups, open comboboxes, ... and
  `data-nv-spatial-nav="off"` subtrees. Collapsed pickers (drop-down `<select>`, closed
  combobox) and spinbuttons own none: Select opens them, so a form column never dead-ends.

Re-entrancy: no `RefCell` borrow is held while DOM focus / scroll / click run or while app
code (the action handler) runs, so `focusin` listeners and handlers may use the controller.

Off `wasm32` the DOM steps are no-ops, so the decision logic is natively testable: register
nodes through [`WebTvController::with_engine`](https://docs.rs/nativeview-tv-web/latest/nativeview_tv_web/?search=WebTvController%3A%3Awith_engine) and run keys with
[`WebBackend::run_key_down`](https://docs.rs/nativeview-tv-web/latest/nativeview_tv_web/?search=WebBackend%3A%3Arun_key_down).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
