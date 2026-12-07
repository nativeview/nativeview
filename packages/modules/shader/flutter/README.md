# nativeview_shader_flutter

Flutter `NvTablePainter` leaf for `nv.shader` (`packages/modules/shader`):

- Plugs `NvShaderTablePainter` into `NvScenePainter` (`tableKey => ShaderTable.key`).
- Decodes `nv.shader` rows along with `nv.res.shader_uniforms` and `nv.res.shader_source` resources.
- Supports an optional `FragmentProgram` hook for custom GPU fragment shaders plus built-in cached `ui.Image` preset rendering via `renderShaderPresetRgba`.
- Bounds GPU image memory with LRU eviction and `onMemoryPressure` / `dispose()` cleanup, and honors `NvShaderFlags.clipToBounds` with rounded border-radius clipping.
