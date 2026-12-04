# `nativeview-date-text-skia`

Thin Skia (`nativeview-backend-skia`) leaf adapter painting `nativeview-date-text` `DateText` nodes directly
onto Skia canvases with zero hot-path heap allocations.

## Role & API

- Exports `DateTextSkiaSystem` implementing `SkiaTableSystem` for `DateText` (`nv.date_text`).
- Formats timers, countdowns, dates, and fallback strings into a stack buffer via
  `DateTextRef::format_into_writer` and paints crisp glyphs via `draw_bitmap_text_skia`.
- Respects node `Typography` (`font_size`, `font_weight`, `text_align`, `color`) when attached.

## Invariants

- Leaf backend adapter only; `nativeview-backend-skia` has zero dependency on `nativeview-date-text`.
- Zero heap allocations on the `paint` hot path (verified with `nativeview_test_support::CountingAlloc`).

## Verification

```bash
cargo test -p nativeview-date-text-skia
```
