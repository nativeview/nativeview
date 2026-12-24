import { NvShaderPreset } from '../ts/nv_shader_tables.generated.ts';
import { sanitizeShaderF32, type ShaderUniformMap } from './uniforms.ts';

type Rgb = readonly [number, number, number];

const DEF_MESH_A: Rgb = [37 / 255, 99 / 255, 235 / 255];
const DEF_MESH_B: Rgb = [124 / 255, 58 / 255, 237 / 255];
const DEF_MESH_C: Rgb = [14 / 255, 165 / 255, 233 / 255];
const DEF_MESH_D: Rgb = [236 / 255, 72 / 255, 153 / 255];

const DEF_AURORA_PRIMARY: Rgb = [34 / 255, 211 / 255, 238 / 255];
const DEF_AURORA_SECONDARY: Rgb = [168 / 255, 85 / 255, 247 / 255];
const DEF_AURORA_BG: Rgb = [9 / 255, 13 / 255, 28 / 255];

const DEF_RIPPLE_A: Rgb = [15 / 255, 23 / 255, 42 / 255];
const DEF_RIPPLE_B: Rgb = [56 / 255, 189 / 255, 248 / 255];

const DEF_NOISE_TINT: Rgb = [226 / 255, 232 / 255, 240 / 255];
const DEF_NOISE_BG: Rgb = [24 / 255, 24 / 255, 32 / 255];

const DEF_GLASS_TINT: Rgb = [30 / 255, 41 / 255, 59 / 255];

function clamp01(v: number): number {
  return v < 0 ? 0 : v > 1 ? 1 : v;
}

function clamp(v: number, lo: number, hi: number): number {
  return v < lo ? lo : v > hi ? hi : v;
}

function toU8(v: number): number {
  const c = Number.isFinite(v) ? clamp01(v) : 0;
  return (c * 255 + 0.5) | 0;
}

function rgbOr(uniforms: ShaderUniformMap | null | undefined, name: string, def: Rgb): Rgb {
  const v = uniforms?.[name];
  if (Array.isArray(v) && v.length >= 3) {
    return [Number(v[0]) || 0, Number(v[1]) || 0, Number(v[2]) || 0];
  }
  return def;
}

function floatOr(uniforms: ShaderUniformMap | null | undefined, name: string, def: number): number {
  const v = uniforms?.[name];
  return typeof v === 'number' && Number.isFinite(v) ? v : def;
}

function vec2Or(
  uniforms: ShaderUniformMap | null | undefined,
  name: string,
  def: readonly [number, number],
): readonly [number, number] {
  const v = uniforms?.[name];
  if (Array.isArray(v) && v.length >= 2) {
    return [Number(v[0]) || 0, Number(v[1]) || 0];
  }
  return def;
}

/**
 * Deterministic CPU reference evaluator for all 5 built-in `NvShaderPreset`s and the `Custom`
 * dark-slate fallback `(15, 23, 42, 255)`.
 */
export function evalShaderPresetRgba(
  preset: number,
  u: number,
  v: number,
  timeS: number,
  uniforms?: ShaderUniformMap | null,
): readonly [number, number, number, number] {
  const su = sanitizeShaderF32(u);
  const sv = sanitizeShaderF32(v);
  const time = sanitizeShaderF32(timeS);

  switch (preset) {
    case NvShaderPreset.MESH_GRADIENT: {
      const ca = rgbOr(uniforms, 'uColorA', DEF_MESH_A);
      const cb = rgbOr(uniforms, 'uColorB', DEF_MESH_B);
      const cc = rgbOr(uniforms, 'uColorC', DEF_MESH_C);
      const cd = rgbOr(uniforms, 'uColorD', DEF_MESH_D);
      const t = time * floatOr(uniforms, 'uSpeed', 1.0);
      const wx = clamp01(su + 0.12 * Math.sin(sv * Math.PI + t));
      const wy = clamp01(sv + 0.12 * Math.cos(su * Math.PI - t * 0.8));
      const sx = wx * wx * (3 - 2 * wx);
      const sy = wy * wy * (3 - 2 * wy);
      const topR = ca[0] + (cb[0] - ca[0]) * sx;
      const topG = ca[1] + (cb[1] - ca[1]) * sx;
      const topB = ca[2] + (cb[2] - ca[2]) * sx;
      const botR = cc[0] + (cd[0] - cc[0]) * sx;
      const botG = cc[1] + (cd[1] - cc[1]) * sx;
      const botB = cc[2] + (cd[2] - cc[2]) * sx;
      return [
        toU8(topR + (botR - topR) * sy),
        toU8(topG + (botG - topG) * sy),
        toU8(topB + (botB - topB) * sy),
        255,
      ];
    }

    case NvShaderPreset.AURORA_GLOW: {
      const primary = rgbOr(uniforms, 'uPrimary', DEF_AURORA_PRIMARY);
      const secondary = rgbOr(uniforms, 'uSecondary', DEF_AURORA_SECONDARY);
      const bg = rgbOr(uniforms, 'uBackground', DEF_AURORA_BG);
      const intensity = clamp(floatOr(uniforms, 'uIntensity', 0.85), 0, 2);
      const t = time * floatOr(uniforms, 'uSpeed', 1.0);
      const w1 = 0.5 + 0.5 * Math.sin(su * 5.0 + t * 1.1 + 0.6 * Math.cos(sv * 3.0 - t * 0.7));
      const w2 = 0.5 + 0.5 * Math.cos(su * 3.5 - t * 0.9 + 0.8 * Math.sin(sv * 4.0 + t * 0.5));
      const band = Math.exp(-Math.pow((sv - (0.45 + 0.18 * (w1 - 0.5))) * 3.2, 2));
      const mixT = clamp01(w2);
      const glowR = (primary[0] * (1 - mixT) + secondary[0] * mixT) * band * intensity;
      const glowG = (primary[1] * (1 - mixT) + secondary[1] * mixT) * band * intensity;
      const glowB = (primary[2] * (1 - mixT) + secondary[2] * mixT) * band * intensity;
      return [toU8(bg[0] + glowR), toU8(bg[1] + glowG), toU8(bg[2] + glowB), 255];
    }

    case NvShaderPreset.RIPPLE_WAVE: {
      const ca = rgbOr(uniforms, 'uColorA', DEF_RIPPLE_A);
      const cb = rgbOr(uniforms, 'uColorB', DEF_RIPPLE_B);
      const center = vec2Or(uniforms, 'uCenter', [0.5, 0.5]);
      const freq = floatOr(uniforms, 'uFrequency', 18.0);
      const amp = floatOr(uniforms, 'uAmplitude', 0.65);
      const speed = floatOr(uniforms, 'uSpeed', 2.5);
      const dx = su - center[0];
      const dy = sv - center[1];
      const dist = Math.hypot(dx, dy);
      const wave = 0.5 + 0.5 * Math.sin(dist * freq - time * speed);
      const falloff = Math.exp(-dist * 2.5);
      const k = clamp01(wave * falloff * amp);
      return [
        toU8(ca[0] + (cb[0] - ca[0]) * k),
        toU8(ca[1] + (cb[1] - ca[1]) * k),
        toU8(ca[2] + (cb[2] - ca[2]) * k),
        255,
      ];
    }

    case NvShaderPreset.NOISE_GRAIN: {
      const tint = rgbOr(uniforms, 'uTint', DEF_NOISE_TINT);
      const bg = rgbOr(uniforms, 'uBackground', DEF_NOISE_BG);
      const amount = clamp01(floatOr(uniforms, 'uAmount', 0.28));
      const scale = Math.max(1.0, floatOr(uniforms, 'uScale', 64.0));
      const gx = Math.floor(su * scale);
      const gy = Math.floor(sv * scale);
      const frame = Math.floor(time * 24.0);
      const h = Math.sin(gx * 12.9898 + gy * 78.233 + frame * 37.719) * 43758.5453;
      const n = h - Math.floor(h);
      const k = clamp01(n * amount);
      return [
        toU8(bg[0] + (tint[0] - bg[0]) * k),
        toU8(bg[1] + (tint[1] - bg[1]) * k),
        toU8(bg[2] + (tint[2] - bg[2]) * k),
        255,
      ];
    }

    case NvShaderPreset.CHROMATIC_GLASS: {
      const tint = rgbOr(uniforms, 'uTint', DEF_GLASS_TINT);
      const dispersion = floatOr(uniforms, 'uDispersion', 0.25);
      const intensity = clamp01(floatOr(uniforms, 'uIntensity', 0.75));
      const t = time * floatOr(uniforms, 'uSpeed', 1.0);
      const ang = (su * 2.0 + sv * 1.5) * Math.PI + t * 0.7;
      const rShift = 0.5 + 0.5 * Math.sin(ang);
      const gShift = 0.5 + 0.5 * Math.sin(ang + dispersion * 2.0943951);
      const bShift = 0.5 + 0.5 * Math.sin(ang + dispersion * 4.1887902);
      return [
        toU8(tint[0] + rShift * 0.45 * intensity),
        toU8(tint[1] + gShift * 0.45 * intensity),
        toU8(tint[2] + bShift * 0.45 * intensity),
        255,
      ];
    }

    default:
      return [15, 23, 42, 255];
  }
}

/**
 * Renders a built-in preset into a caller-provided RGBA8 `Uint8ClampedArray` / `Uint8Array`
 * (`width * height * 4` bytes).
 */
export function renderShaderPresetRgba(
  preset: number,
  width: number,
  height: number,
  timeS: number,
  out: Uint8ClampedArray | Uint8Array,
  uniforms?: ShaderUniformMap | null,
): boolean {
  if (width <= 0 || height <= 0 || out.length < width * height * 4) return false;
  const invW = 1 / width;
  const invH = 1 / height;
  let offset = 0;
  for (let y = 0; y < height; y++) {
    const v = (y + 0.5) * invH;
    for (let x = 0; x < width; x++) {
      const u = (x + 0.5) * invW;
      const [r, g, b, a] = evalShaderPresetRgba(preset, u, v, timeS, uniforms);
      out[offset] = r;
      out[offset + 1] = g;
      out[offset + 2] = b;
      out[offset + 3] = a;
      offset += 4;
    }
  }
  return true;
}
