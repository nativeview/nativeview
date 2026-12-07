# `nativeview-gpu-canvas-wgpu`

`wgpu`-backed renderer leaf for [`nativeview-gpu-canvas`](../README.md) targeting Metal, Vulkan, D3D12, GLES, and WebGPU/WebGL2 without coupling the pure-Rust scene/spatial/layout root crate to GPU or browser APIs.

## Capabilities

- **`GpuCanvasRenderer`**: 4-draw-call retained instanced SDF pipeline (quadratic Bézier edges, rounded rectangles, circles, and instanced R8/SDF glyph labels).
- **Retained grow-only GPU buffers**: pure pan/zoom frames update only the 32-byte `CameraUniform` with zero vertex or glyph-atlas re-upload.
- **Dirty-generation tracking (`RenderStats`)**: reports geometry, glyph quad, and atlas texture upload activity per frame.
