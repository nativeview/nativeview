# `nativeview-lottie-tui`

Terminal `TuiTableSystem` leaf for `nativeview-lottie` (`nv.lottie`).

Rasterizes evaluated Lottie vector paths and fills onto terminal cells using Braille and block glyphs while preserving 0 Hz idle behavior when paused or scrubbed.

## Integration

- Register `LottieTuiSystem::new()` on `TuiBackend` via `register_table_system`.
- Reads `nv.lottie` rows and `nv.res.lottie` resources directly from `NodeStore`.
