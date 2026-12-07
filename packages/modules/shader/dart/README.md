# nativeview_shader_dart

Pure-Dart core for `nv.shader` (`packages/modules/shader`):

- Generated `ShaderTable` and `NvShaderPreset` specs (`nv_shader_tables.generated.dart`).
- Zero-copy decoders and canonical encoders for `nv.res.shader_uniforms` (`NvShaderUniformsView`, `encodeShaderUniforms`) and `nv.res.shader_source` (`NvShaderSourceView`, `encodeShaderSource`).
- Deterministic CPU reference evaluator (`evalShaderPresetRgba`, `renderShaderPresetRgba`) matching `packages/modules/shader/src/cpu.rs` across all five built-in presets and the custom fallback.

Uses zero `dart:ffi` and zero `dart:io` APIs so it runs identically on the Dart VM and `dart2js`.
