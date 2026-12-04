# `nativeview-resources`

Shared zero-copy resource and memory-pressure primitives for Native View Engine:

- `external_frame`: lock-free external-frame lease registry (`ExternalFrameRegistry`,
  `ExternalFrameLease`, `ExternalTextureId`, `ExternalMirrorMode`) shared between camera/video
  producers and GPU/native backends.
- [`MemoryPressureLevel`]: canonical OS memory-pressure tier (`Moderate`, `Background`, `Critical`).
- [`next_nonzero_u64`]: monotonic non-zero 64-bit identifier allocator skipping the `0` sentinel.
