# nativeview_particles_dart

Pure-Dart core of `nv.particles` (`packages/modules/particles`):

- Generated `ParticlesTable`, shape, emitter and emission specs, and the shared `NvParticlesPolicy` constants.
- `ParticlesProps`: finite emitter settings with the presets of `NvParticlesPreset`.
- `ParticlePool`: a fixed-capacity simulation on typed data that allocates nothing per frame.

It uses neither `dart:ffi` nor `dart:io`, so it runs on the Dart VM and on the web. Widgets are in `nativeview_particles_flutter`.
