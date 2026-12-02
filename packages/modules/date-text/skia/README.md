# `nve-date-text-skia`

Thin Skia (`nve-backend-skia`) leaf adapter painting `nve-date-text` `DateText` nodes directly
onto Skia canvases with zero hot-path heap allocations.

## Role & API

- Exports `DateTextSkiaSystem` implementing `SkiaTableSystem` for `DateText` (`nve.date_text`).
- Formats timers, countdowns, dates, and fallback strings into a stack buffer via
  `DateTextRef::format_into_writer` and paints crisp glyphs via `draw_bitmap_text_skia`.
- Respects node `Typography` (`font_size`, `font_weight`, `text_align`, `color`) when attached.

## Invariants

- Leaf backend adapter only; `nve-backend-skia` has zero dependency on `nve-date-text`.
- Zero heap allocations on the `paint` hot path (verified with `nve_test_support::CountingAlloc`).

## Verification

```bash
cargo test -p nve-date-text-skia
```
