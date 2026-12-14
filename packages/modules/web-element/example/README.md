# `nativeview-example-web-element-showcase`

Standalone Web/WASM and SSR showcase colocated inside `packages/modules/web-element/example/`, built on `nativeview-view` (`view!`), `nativeview-ui`, `nativeview-web-element` (`WebElement`, `WebElementAttrs`), and `nativeview-web-element-web` (`WebElementWebSystem`).

## What It Exercises

- **Existing CSS classes** — Cycle Tone changes the class list supplied by `.classes(...)`. The selectors in [status-card.css](./web/status-card.css) set the accent used by the Web Component's label and badges. Toggle the style to change the host's `TypedStyle` independently.
- **CSS precedence** — The browser test loads the same accent stylesheet, then temporarily overrides the top padding with an unlayered `:where(.status-card)` rule. Removing the rule restores the padding from `TypedStyle`.
- **Observed attributes** — Increment Count updates the component's `count` without firing its `tone` callback again.
- **Custom element mounting (`<nv-status-card>`)**: attaches `WebElement` and `WebElementAttrs` (`tone`, `label`, `count`, optional `data-state`, and optional `aria-label`) via `table_effect`, backed by a registered Web Component with open Shadow DOM in [`web/index.html`](./web/index.html).
- **Attribute sanitization**: includes an intentionally unsafe `onclick` attribute in `WebElementAttrs` and verifies that `WebElementWebSystem` strips it in both SSR and live DOM commits.
- **Tag validation**: native SSR tests verify that valid custom tags emit `<nv-status-card>` while banned or invalid tags (`script`, `iframe`, `style`, `svg`, `1bad`, `bad tag`, empty string) are rejected and fall back to `<div>`.
- **Attribute removal and core handoff (ADR-019)**: toggling optional element attributes removes `data-state` via `retain_slot_attrs` and hands `aria-label` back to the node's core `Accessibility::label` in the same commit.
- **Custom-element `classList` preservation (ADR-019)**: toggling core `TypedStyle` updates on `<nv-status-card>` updates only core class tokens through `classList`, leaving the component-added `hydrated` class intact.

## Build, Run & Verify

```bash
# Native SSR unit tests
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/web-element/example/Cargo.toml

# Native clippy (-D warnings)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/web-element/example/Cargo.toml --no-deps --all-targets -- -D warnings

# Web / wasm32-unknown-unknown clippy (-D warnings)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/web-element/example/Cargo.toml --target wasm32-unknown-unknown --features web --no-deps --all-targets -- -D warnings

# Live headless-Chrome wasm-bindgen-test verification
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/web-element/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```
