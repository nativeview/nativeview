# `nativeview-glass-tui`

Terminal `TuiTableSystem` leaf for `nativeview-glass` (`nv.glass`).

Translates Liquid Glass nodes into translucent color-blended terminal surfaces with specular border highlights so glass chrome remains legible in ANSI terminals.

## Integration

- Call `nativeview_glass_tui::register_on(&mut backend)` on a `TuiBackend`.
- Reads `nv.glass` rows directly from `NodeStore`.
