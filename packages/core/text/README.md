# `nativeview-text`

Skia-free text shaping, layout measurement, rich multi-run paragraph shaping, glyph outline extraction, and OS font discovery for Native View Engine, powered by `cosmic-text` (HarfBuzz / `harfrust`) and `skrifa`.

## Capabilities

- **`CosmicTextEngine`**: Thread-safe `nativeview_layout::TextMeasurer` with bounded LRU measurement and paragraph hit-test caches, lock-free thread-local L1 cache, and `MemoryTrimParticipant` integration.
- **Backend-neutral shaping**: `ShapedRuns` / `ShapedGlyph` and `ShapedParagraph` / `ParagraphGlyph` shared across raster (`nativeview-backend-skia`) and vector (`nativeview-backend-svg`) renderers.
- **Cached glyph outlines**: `CosmicTextEngine::glyph_outline` and `glyph_outline_scaled` extract unscaled font-unit vector contours (`OutlineCommand`) via `skrifa` with zero heap allocations on cache hits.
- **CSS font-family resolution & generic overrides**: Resolves CSS `font-family` stacks left-to-right (supporting runtime [`GenericFamily`] mappings and installed OS defaults without short-circuiting on uninstalled generic defaults) and selects installed OS families deterministically.
- **Synchronous full-DB loading**: `CosmicTextEngine::new_with_full_system_fonts` and `ensure_full_system_fonts_loaded` give headless and one-shot exporters a complete font database with no async scan race.
