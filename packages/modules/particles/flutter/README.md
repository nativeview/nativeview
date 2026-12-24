# nativeview_particles_flutter

Flutter leaf of `nv.particles` (`packages/modules/particles`):

- `NvParticles`: a widget for confetti, sparkles and bursts, usable without a NativeView scene.
- `NvParticlesTablePainter`: paints `nv.particles` rows of a scene through `NvScenePainter`.
- Respects reduced motion and requests no frames while nothing moves.

It exports `nativeview_particles_dart`, which holds the simulation.
