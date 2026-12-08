# `nativeview-example-text-input-showcase`

Standalone interactive text-input showcase colocated inside `packages/modules/text-input/example/`, built on `nativeview-view` (`view!`), `nativeview-ui` (`TextInput`), and `nativeview-text-input` (`InputKind`, `InputMode`, `AutofillHint`, `TextInputSpans`, `TextInputEvent`, `is_password_input`, `effective_multiline`).

## What It Exercises

- **5 field presets**:
  - `Plain Text` (`InputKind::Text`, `InputMode::Text`, `AutofillHint::Name`)
  - `Email` (`InputKind::Email`, `InputMode::Email`, `AutofillHint::Email`)
  - `Password` (`secure: true`, `multiline: true` — verifies `effective_multiline == false`, bullet masking on Skia, and `<input type="password">` on Web)
  - `Multiline` (`multiline: true` — multi-line editor on Skia and `<textarea>` on Web)
  - `Styled Spans` (inline `TextInputSpans` with bold color, monospace badge highlight, italic underline, and strikethrough)
- **Live toggles & controlled resets**: toggle `Secure`, `Multiline`, `Read Only`, and `Spans`, or trigger `Reset` / `Clear` (incrementing `value_gen` for controlled sync).
- **Live event telemetry**: tracks `TextInputEvent::Change` and `TextInputEvent::Submit` counts, character count, and effective mode.
- **Desktop Skia and Web `<input>` / `<textarea>` targets**:
  - Desktop Skia binary (`text-input-showcase`): opens an interactive window with `TextInputSkiaSystem`, or runs headless CPU-Skia pixel verification via `--headless-smoke` (with optional `--screenshot <path>`).
  - Web WASM (`--features web`): mounts `WebBackend` + `TextInputWebSystem` into [`web/index.html`](./web/index.html) via `start_text_input_showcase("app")`.

## Build, Run & Verify

```bash
# Rust tests (span/preset invariants + CPU-Skia pixel and event verification)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/text-input/example/Cargo.toml

# Clippy (-D warnings)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/text-input/example/Cargo.toml --no-deps --all-targets -- -D warnings

# Headless Skia smoke test (with optional --screenshot <path>)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/text-input/example/Cargo.toml -- --headless-smoke

# Interactive Skia desktop window
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/text-input/example/Cargo.toml

# Web / wasm32-unknown-unknown clippy check (WebBackend + TextInputWebSystem)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/text-input/example/Cargo.toml --target wasm32-unknown-unknown --features web --no-deps --all-targets -- -D warnings

# Live headless-Chrome wasm-bindgen-test verification
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/text-input/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```
