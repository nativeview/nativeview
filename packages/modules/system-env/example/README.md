# `nativeview-system-env` Standalone Showcase Example

Pure-spec cross-platform showcase exercising `nativeview-system-env` (`NV_MOD_SYSTEM_ENV_SERVICE_ID = 0x0014`) over Direct-FFI (`DirectSystemEnvClient::get_theme` & `get_locale`) on both Skia desktop (`MemorySystemEnv` with live mutation presets) and Web/WASM (`WebSystemEnv` reading live `matchMedia`, `devicePixelRatio`, `navigator.language`, and `Intl`):

- Live `RawThemeSnapshot` readout: color scheme, contrast level, reduced motion, reduced transparency, packed RGBA accent color, font scale, and display scale factor (DPR),
- Live `LocaleSnapshot` readout: normalized BCP-47 tag, language, region, LTR/RTL text direction, 12h/24h clock preference, and IANA timezone,
- Dynamic `ThemeProvider` re-theming driven directly by the live `RawThemeSnapshot` (Light / Dark / High Contrast),
- Live `EVENT_THEME_CHANGED` and `EVENT_LOCALE_CHANGED` Direct-FFI event subscriptions plus manual Refresh button.

## Run Desktop Skia Window

```bash
cargo run --manifest-path packages/modules/system-env/example/Cargo.toml
```

## Run Headless Skia Smoke & Screenshot

```bash
cargo run --manifest-path packages/modules/system-env/example/Cargo.toml -- --headless-smoke
cargo run --manifest-path packages/modules/system-env/example/Cargo.toml -- --screenshot /tmp/system-env-showcase.png
```

## Run Native Headless & CPU-Skia Verification

```bash
cargo test --manifest-path packages/modules/system-env/example/Cargo.toml
```

## Run Live Browser (`wasm32`) Verification

```bash
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  cargo test --manifest-path packages/modules/system-env/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```

## Build Web Bundle

```bash
wasm-pack build packages/modules/system-env/example --target web --out-dir web/pkg -- --features web
```

Then serve `packages/modules/system-env/example/web/` with any static HTTP server and open `index.html`.
