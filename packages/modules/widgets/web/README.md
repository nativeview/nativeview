# `nativeview-widgets-web`

Web DOM & SSR Studio preview leaf for `packages/modules/widgets` (`docs/design/archive/widgets.md` §1.2, §3.2):

- **`WidgetWebSystem`** (`WebTableSystem` for `nv.widget.style` and `nv.widget.action`):
  - Synchronizes `data-nv-widget-accentable`, `data-nv-widget-privacy-sensitive`, `data-nv-widget-container-shape`, `data-nv-widget-image-accent`, and `data-nv-widget-action-id` (formatted on the stack with zero heap allocations), plus toggle/route hints with 100% SSR and live DOM commit/clear/detach parity.
  - Call `WidgetWebSystem::register(&mut web_backend)` to register both table slots in one call.
- **`WidgetPreviewSurface` & `WidgetPreviewConfig`**:
  - Renders live multi-family Studio widget previews (`SystemSmall` through `AccessoryInline` and Live Activity families) across `Light`, `Dark`, and `Tinted` appearances with an interactive privacy-redaction toggle — compiling cleanly on both native and `wasm32-unknown-unknown` with zero native OS dependencies.

## Verification

```bash
cargo test -p nativeview-widgets-web
cargo clippy -p nativeview-widgets-web --all-targets -- -D warnings
cargo check --target wasm32-unknown-unknown -p nativeview-widgets-web
cargo clippy --target wasm32-unknown-unknown -p nativeview-widgets-web -- -D warnings
cargo bench -p nativeview-widgets-web -- --quick
```
