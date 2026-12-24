import { NvShaderPolicy } from '../ts/nv_shader_policy.generated.ts';
import { NvShaderPreset } from '../ts/nv_shader_tables.generated.ts';

export type ShaderPresetInput =
  | number
  | 'mesh-gradient'
  | 'mesh_gradient'
  | 'aurora-glow'
  | 'aurora_glow'
  | 'ripple-wave'
  | 'ripple_wave'
  | 'noise-grain'
  | 'noise_grain'
  | 'chromatic-glass'
  | 'chromatic_glass'
  | 'custom';

export type ShaderUniformValue =
  | number
  | readonly [number, number]
  | readonly [number, number, number]
  | readonly [number, number, number, number];

export type ShaderUniformMap = Readonly<Record<string, ShaderUniformValue>>;

export interface ShaderSourceValidation {
  readonly ok: boolean;
  readonly reason?: string;
}

export function sanitizeShaderF32(v: number): number {
  if (!Number.isFinite(v) || v === 0) return 0;
  return Math.fround(v);
}

/** The preset of a number or a name; anything unknown, as in a mistyped attribute, is the default. */
export function parseShaderPreset(value: ShaderPresetInput | (string & {}) | null | undefined): number {
  if (typeof value === 'number' && Number.isFinite(value)) {
    const v = value | 0;
    if (v >= NvShaderPreset.CUSTOM && v <= NvShaderPreset.CHROMATIC_GLASS) return v;
    return NvShaderPreset.MESH_GRADIENT;
  }
  if (typeof value === 'string') {
    const lower = value.trim().toLowerCase();
    if (lower === 'custom' || lower === '0') return NvShaderPreset.CUSTOM;
    if (lower === 'mesh-gradient' || lower === 'mesh_gradient' || lower === '1') {
      return NvShaderPreset.MESH_GRADIENT;
    }
    if (lower === 'aurora-glow' || lower === 'aurora_glow' || lower === '2') return NvShaderPreset.AURORA_GLOW;
    if (lower === 'ripple-wave' || lower === 'ripple_wave' || lower === '3') return NvShaderPreset.RIPPLE_WAVE;
    if (lower === 'noise-grain' || lower === 'noise_grain' || lower === '4') return NvShaderPreset.NOISE_GRAIN;
    if (lower === 'chromatic-glass' || lower === 'chromatic_glass' || lower === '5') {
      return NvShaderPreset.CHROMATIC_GLASS;
    }
  }
  return NvShaderPreset.MESH_GRADIENT;
}

export function encodeShaderFlags(animate: boolean, clipToBounds: boolean, paused: boolean): number {
  let flags = 0;
  if (animate) flags |= NvShaderPolicy.shaderFlagAnimate;
  if (clipToBounds) flags |= NvShaderPolicy.shaderFlagClipToBounds;
  if (paused) flags |= NvShaderPolicy.shaderFlagPaused;
  return flags;
}

export function isShaderRunning(flags: number): boolean {
  return (
    (flags & NvShaderPolicy.shaderFlagAnimate) !== 0 &&
    (flags & NvShaderPolicy.shaderFlagPaused) === 0
  );
}

export function clampRasterDimension(value: number): number {
  if (!Number.isFinite(value) || value <= 0) return 0;
  return Math.min(Math.max(1, Math.ceil(value)), NvShaderPolicy.maxShaderRasterDim);
}

export function validateUniformMap(uniforms: ShaderUniformMap | null | undefined): ShaderSourceValidation {
  if (!uniforms) return { ok: true };
  const keys = Object.keys(uniforms);
  if (keys.length > NvShaderPolicy.maxShaderUniforms) {
    return { ok: false, reason: `too many uniforms (max ${NvShaderPolicy.maxShaderUniforms})` };
  }
  for (const k of keys) {
    if (k.length === 0 || k.length > NvShaderPolicy.maxUniformNameBytes) {
      return { ok: false, reason: `invalid uniform name length for "${k}"` };
    }
  }
  return { ok: true };
}

export function validateGlslSource(glsl: string): ShaderSourceValidation {
  if (glsl.length === 0) return { ok: false, reason: 'empty shader source' };
  if (glsl.length > NvShaderPolicy.maxShaderSourceBytes) {
    return { ok: false, reason: `shader source exceeds ${NvShaderPolicy.maxShaderSourceBytes} bytes` };
  }
  return { ok: true };
}

export function validateSpirvWords(words: Uint32Array): ShaderSourceValidation {
  const byteLen = words.byteLength;
  if (words.length < NvShaderPolicy.shaderSpirvMinWords) {
    return { ok: false, reason: 'SPIR-V payload shorter than header' };
  }
  if (byteLen > NvShaderPolicy.maxShaderSpirvBytes) {
    return { ok: false, reason: `SPIR-V exceeds ${NvShaderPolicy.maxShaderSpirvBytes} bytes` };
  }
  if (words[0] !== NvShaderPolicy.shaderSpirvMagic) {
    return { ok: false, reason: 'invalid SPIR-V magic word' };
  }
  return { ok: true };
}

/**
 * Extracts the GLSL ES 3.00 UTF-8 string from a canonical `nv.res.shader_source` byte buffer,
 * matching the binary layout defined by `NvShaderPolicy`.
 */
export function extractGlslFromShaderSourceBytes(bytes: Uint8Array): string | null {
  const headerWords = NvShaderPolicy.shaderSourceHeaderWords;
  const textTargets = NvShaderPolicy.shaderSourceTextTargets;
  const minHeaderBytes = (headerWords + textTargets) * 4;
  if (bytes.byteLength < minHeaderBytes || (bytes.byteLength & 3) !== 0) return null;
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const spirvWords = dv.getUint32(12, true);
  if (spirvWords * 4 > NvShaderPolicy.maxShaderSpirvBytes) return null;
  const lenTableOffset = (headerWords + spirvWords) * 4;
  if (lenTableOffset + textTargets * 4 > bytes.byteLength) return null;
  const skslLen = dv.getUint32(lenTableOffset, true);
  const glslLen = dv.getUint32(lenTableOffset + 4, true);
  if (glslLen === 0 || glslLen > NvShaderPolicy.maxShaderSourceBytes) return null;
  const skslPadded = (skslLen + 3) & ~3;
  const glslStart = lenTableOffset + textTargets * 4 + skslPadded;
  if (glslStart + glslLen > bytes.byteLength) return null;
  return new TextDecoder().decode(bytes.subarray(glslStart, glslStart + glslLen));
}
