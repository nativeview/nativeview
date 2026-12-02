# `nve-widgets-web`

Web DOM & SSR Studio preview leaf for `packages/modules/widgets` (`docs/design/widgets.md` §1.2, §3.2):

- **`WidgetWebSystem`** (`WebTableSystem` for `nve.widget.style` and `nve.widget.action`):
  - Synchronizes `data-nve-widget-accentable`, `data-nve-widget-privacy-sensitive`, `data-nve-widget-container-shape`, `data-nve-widget-image-accent`, and `data-nve-widget-action-id` (formatted on the stack with zero heap allocations), plus toggle/route hints with 100% SSR and live DOM commit/clear/detach parity.
  - Call `WidgetWebSystem::register(&mut web_backend)` to register both table slots in one call.
- **`WidgetPreviewSurface` & `WidgetPreviewConfig`**:
  - Renders live multi-family Studio widget previews (`SystemSmall` through `AccessoryInline` and Live Activity families) across `Light`, `Dark`, and `Tinted` appearances with an interactive privacy-redaction toggle — compiling cleanly on both native and `wasm32-unknown-unknown` with zero native OS dependencies.

## Verification

```bash
cargo test -p nve-widgets-web
cargo clippy -p nve-widgets-web --all-targets -- -D warnings
cargo check --target wasm32-unknown-unknown -p nve-widgets-web
cargo clippy --target wasm32-unknown-unknown -p nve-widgets-web -- -D warnings
cargo bench -p nve-widgets-web -- --quick
```
