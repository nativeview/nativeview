# `nativeview-export-fonts`

Bundled Inter (v4.1, SIL OFL 1.1) and JetBrains Mono (v2.304, SIL OFL 1.1) variable fonts for deterministic cross-OS SVG and PNG exports.

Call `load_bundled_export_fonts` on a `CosmicTextEngine` (or construct an isolated engine with `bundled_export_text_engine`) so `system-ui` / `sans-serif` shape with Inter and `monospace` / `ui-monospace` shape with JetBrains Mono consistently across macOS, Linux, and Windows.

Rust wrapper code is licensed under MIT; bundled font assets are licensed under SIL OFL 1.1.

## Fonts

- `Inter` (v4.1 variable): `sans-serif` / `system-ui` fallback.
- `JetBrains Mono` (v2.304 variable): `monospace` / `ui-monospace` fallback.
