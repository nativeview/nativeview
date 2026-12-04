# `nativeview-text-input-skia`

Skia leaf adapter (`SkiaTableSystem` + `SkiaEditHandler`) for the optional `nv.text_input` table.

- **Direct-paint rendering**: renders focus rings, selection highlights, placeholder text, password
  bullet masking, multiline text, IME preedit underlines, and device-pixel-snapped carets via
  `SkiaRendererCaches`'s per-presenter `DirectPluginCache` slot.
- **Interactive editing**: handles UAX #29 grapheme/word/line movement, BiDi caret navigation,
  clipboard copy/cut/paste, pointer multi-click and drag selection, IME composition, and AccessKit
  edit actions without coupling `nativeview-backend-skia` to `nativeview-text-input`.
