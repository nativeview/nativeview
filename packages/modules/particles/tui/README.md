# `nativeview-particles-tui`

Terminal `TuiTableSystem` leaf for `nativeview-particles` (`nv.particles`).

Renders deterministic particle emitters using Braille and Unicode glyphs in terminal cells while idling at 0 Hz once bursts complete.

## Integration

- Register `ParticlesTuiSystem::new()` on `TuiBackend` via `register_table_system`.
- Shares simulation math and presets with `nativeview-particles`.
