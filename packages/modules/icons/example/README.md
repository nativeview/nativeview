# `nativeview-example-icons-showcase`

Standalone interactive showcase for `nativeview-icons` across Skia desktop and Web/WASM, rendering through `nativeview-ui::Icon` (`nv.svg` via `SvgSkiaSystem` / `SvgWebSystem`) and `nativeview-ui::TextInput` (`TextInputSkiaSystem` / `TextInputWebSystem`).

## What It Exercises

- Runtime `NVIP` v1 binary pack encoding via `IconPackBuilder::new("showcase")` with 8 vector icons (`search`, `star`, `bell`, `settings` non-directional; `arrow-right`, `chevron-right`, `reply`, `log-out` with `IconFlags::MIRROR_RTL`), content-hash blob deduplication, and XXH64 sealing.
- Zero-copy validation with `IconPack::parse`, owned loading with `OwnedIconPack::from_bytes`, and scoped mounting into `IconRegistry` via `provide_icon_registry`.
- Live filter input (`TextInput`) driving `IconPack::suggest(query, 2)` fuzzy typo suggestions (for example typing `"serch"` suggests `"search"`).
- `LayoutDirection::Ltr` / `LayoutDirection::Rtl` toggle verifying `IconFlags::MIRROR_RTL` mirrors directional glyphs while non-directional glyphs stay invariant.
- Size presets (`16px`, `24px`, `36px`), tint color swatches (`Cyan`, `Amber`, `Rose`, `Emerald`), and a live telemetry strip (`NVIP` byte size, XXH64 hash prefix, resolved icon count, active direction, and fuzzy suggestions).

## Running

### Desktop Skia Window

```bash
cargo run --manifest-path packages/modules/icons/example/Cargo.toml
```

### Headless CPU-Skia Smoke & Screenshot

```bash
cargo run --manifest-path packages/modules/icons/example/Cargo.toml -- --headless-smoke --screenshot /tmp/nv-icons-showcase.png
```

### Unit Tests

```bash
cargo test --manifest-path packages/modules/icons/example/Cargo.toml
```

### Live Headless Chrome Browser Test (`wasm32`)

```bash
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  cargo test --manifest-path packages/modules/icons/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```
