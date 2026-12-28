/// Deterministic CPU reference evaluator for all 5 built-in [NvShaderPreset]s and the `Custom`
/// fallback (matching `packages/modules/shader/src/{presets.rs, cpu.rs}`).
library;

import 'dart:math' as math;
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';

import 'nv_shader_policy.generated.dart';
import 'nv_shader_tables.generated.dart';
import 'uniforms.dart';

/// Maximum per-axis rasterization dimension in physical pixels across host renderers.
const int nvMaxShaderRasterDim = NvShaderPolicy.maxShaderRasterDim;

/// Precomputed `xxh64(name, 0)` keys for all built-in preset uniform names.
abstract final class NvShaderUniformKeys {
  static final Key64 colorA = constId('uColorA');
  static final Key64 colorB = constId('uColorB');
  static final Key64 colorC = constId('uColorC');
  static final Key64 colorD = constId('uColorD');
  static final Key64 primary = constId('uPrimary');
  static final Key64 secondary = constId('uSecondary');
  static final Key64 background = constId('uBackground');
  static final Key64 tint = constId('uTint');
  static final Key64 center = constId('uCenter');
  static final Key64 speed = constId('uSpeed');
  static final Key64 intensity = constId('uIntensity');
  static final Key64 frequency = constId('uFrequency');
  static final Key64 amplitude = constId('uAmplitude');
  static final Key64 amount = constId('uAmount');
  static final Key64 scale = constId('uScale');
  static final Key64 dispersion = constId('uDispersion');
}

const (double, double, double, double) _defMeshA = (37 / 255.0, 99 / 255.0, 235 / 255.0, 1.0);
const (double, double, double, double) _defMeshB = (124 / 255.0, 58 / 255.0, 237 / 255.0, 1.0);
const (double, double, double, double) _defMeshC = (14 / 255.0, 165 / 255.0, 233 / 255.0, 1.0);
const (double, double, double, double) _defMeshD = (236 / 255.0, 72 / 255.0, 153 / 255.0, 1.0);

const (double, double, double, double) _defAuroraPrimary = (34 / 255.0, 211 / 255.0, 238 / 255.0, 1.0);
const (double, double, double, double) _defAuroraSecondary = (168 / 255.0, 85 / 255.0, 247 / 255.0, 1.0);
const (double, double, double, double) _defAuroraBg = (9 / 255.0, 13 / 255.0, 28 / 255.0, 1.0);

const (double, double, double, double) _defRippleA = (15 / 255.0, 23 / 255.0, 42 / 255.0, 1.0);
const (double, double, double, double) _defRippleB = (56 / 255.0, 189 / 255.0, 248 / 255.0, 1.0);

const (double, double, double, double) _defNoiseTint = (226 / 255.0, 232 / 255.0, 240 / 255.0, 1.0);
const (double, double, double, double) _defNoiseBg = (24 / 255.0, 24 / 255.0, 32 / 255.0, 1.0);

const (double, double, double, double) _defGlassTint = (30 / 255.0, 41 / 255.0, 59 / 255.0, 1.0);

const double _tau = math.pi * 2.0;

int _toU8(double v) {
  final clamped = v.isFinite ? (v < 0.0 ? 0.0 : (v > 1.0 ? 1.0 : v)) : 0.0;
  return (clamped * 255.0 + 0.5).toInt();
}

double _clamp01(double v) => v < 0.0 ? 0.0 : (v > 1.0 ? 1.0 : v);

double _clamp(double v, double lo, double hi) => v < lo ? lo : (v > hi ? hi : v);

(double, double, double) _rgbOr(
  NvShaderUniformsView? uniforms,
  NvShaderParamOverrides? overrides,
  Key64 hash,
  (double, double, double, double) def,
) {
  final c = overrides != null && !overrides.isEmpty
      ? overrides.rgbaOr(hash, uniforms, def)
      : (uniforms == null ? def : uniforms.rgbaByHashOr(hash, def));
  return (c.$1, c.$2, c.$3);
}

double _floatOr(NvShaderUniformsView? uniforms, NvShaderParamOverrides? overrides, Key64 hash, double def) =>
    overrides != null && !overrides.isEmpty
        ? overrides.floatOr(hash, uniforms, def)
        : (uniforms == null ? def : uniforms.floatByHashOr(hash, def));

(double, double) _vec2Or(
  NvShaderUniformsView? uniforms,
  NvShaderParamOverrides? overrides,
  Key64 hash,
  (double, double) def,
) =>
    overrides != null && !overrides.isEmpty
        ? overrides.vec2Or(hash, uniforms, def)
        : (uniforms == null ? def : uniforms.vec2ByHashOr(hash, def));

/// Evaluates a built-in [NvShaderPreset] at normalized `(u, v)` (`(0, 0)` top-left, `(1, 1)`
/// bottom-right) and [timeS], returning 8-bit `(r, g, b, a)`.
(int r, int g, int b, int a) evalShaderPresetRgba(
  int preset,
  double u,
  double v,
  double timeS, [
  NvShaderUniformsView? uniforms,
  NvShaderParamOverrides? overrides,
]) {
  final su = sanitizeShaderF32(u);
  final sv = sanitizeShaderF32(v);
  final time = sanitizeShaderF32(timeS);

  switch (preset) {
    case NvShaderPreset.meshGradient:
      return _evalMeshGradient(
        su, sv, time * _floatOr(uniforms, overrides, NvShaderUniformKeys.speed, 1.0),
        _rgbOr(uniforms, overrides, NvShaderUniformKeys.colorA, _defMeshA),
        _rgbOr(uniforms, overrides, NvShaderUniformKeys.colorB, _defMeshB),
        _rgbOr(uniforms, overrides, NvShaderUniformKeys.colorC, _defMeshC),
        _rgbOr(uniforms, overrides, NvShaderUniformKeys.colorD, _defMeshD),
      );
    case NvShaderPreset.auroraGlow:
      return _evalAuroraGlow(
        su, sv, time * _floatOr(uniforms, overrides, NvShaderUniformKeys.speed, 1.0),
        _rgbOr(uniforms, overrides, NvShaderUniformKeys.primary, _defAuroraPrimary),
        _rgbOr(uniforms, overrides, NvShaderUniformKeys.secondary, _defAuroraSecondary),
        _rgbOr(uniforms, overrides, NvShaderUniformKeys.background, _defAuroraBg),
        _clamp(_floatOr(uniforms, overrides, NvShaderUniformKeys.intensity, 0.85), 0.0, 2.0),
      );
    case NvShaderPreset.rippleWave:
      final center = _vec2Or(uniforms, overrides, NvShaderUniformKeys.center, (0.5, 0.5));
      return _evalRippleWave(
        su, sv, time,
        _rgbOr(uniforms, overrides, NvShaderUniformKeys.colorA, _defRippleA),
        _rgbOr(uniforms, overrides, NvShaderUniformKeys.colorB, _defRippleB),
        center.$1, center.$2,
        _floatOr(uniforms, overrides, NvShaderUniformKeys.frequency, 18.0),
        _floatOr(uniforms, overrides, NvShaderUniformKeys.amplitude, 0.65),
        _floatOr(uniforms, overrides, NvShaderUniformKeys.speed, 2.5),
      );
    case NvShaderPreset.noiseGrain:
      final rawScale = _floatOr(uniforms, overrides, NvShaderUniformKeys.scale, 64.0);
      return _evalNoiseGrain(
        su, sv, time,
        _rgbOr(uniforms, overrides, NvShaderUniformKeys.tint, _defNoiseTint),
        _rgbOr(uniforms, overrides, NvShaderUniformKeys.background, _defNoiseBg),
        _clamp01(_floatOr(uniforms, overrides, NvShaderUniformKeys.amount, 0.28)),
        rawScale < 1.0 ? 1.0 : rawScale,
      );
    case NvShaderPreset.chromaticGlass:
      return _evalChromaticGlass(
        su, sv, time * _floatOr(uniforms, overrides, NvShaderUniformKeys.speed, 1.0),
        _rgbOr(uniforms, overrides, NvShaderUniformKeys.tint, _defGlassTint),
        _floatOr(uniforms, overrides, NvShaderUniformKeys.dispersion, 0.25),
        _clamp01(_floatOr(uniforms, overrides, NvShaderUniformKeys.intensity, 0.75)),
      );
    default:
      return (15, 23, 42, 255);
  }
}

(int, int, int, int) _evalMeshGradient(
  double u,
  double v,
  double t,
  (double, double, double) ca,
  (double, double, double) cb,
  (double, double, double) cc,
  (double, double, double) cd,
) {
  final wx = _clamp01(u + 0.12 * math.sin(v * math.pi + t));
  final wy = _clamp01(v + 0.12 * math.cos(u * math.pi - t * 0.8));
  final sx = wx * wx * (3.0 - 2.0 * wx);
  final sy = wy * wy * (3.0 - 2.0 * wy);
  final topR = ca.$1 + (cb.$1 - ca.$1) * sx;
  final topG = ca.$2 + (cb.$2 - ca.$2) * sx;
  final topB = ca.$3 + (cb.$3 - ca.$3) * sx;
  final botR = cc.$1 + (cd.$1 - cc.$1) * sx;
  final botG = cc.$2 + (cd.$2 - cc.$2) * sx;
  final botB = cc.$3 + (cd.$3 - cc.$3) * sx;
  return (
    _toU8(topR + (botR - topR) * sy),
    _toU8(topG + (botG - topG) * sy),
    _toU8(topB + (botB - topB) * sy),
    255,
  );
}

(int, int, int, int) _evalAuroraGlow(
  double u,
  double v,
  double t,
  (double, double, double) primary,
  (double, double, double) secondary,
  (double, double, double) bg,
  double intensity,
) {
  final wave1 = 0.35 + 0.16 * math.sin(u * 4.2 + t * 0.9) + 0.08 * math.cos(u * 7.5 - t * 0.6);
  final wave2 = 0.62 + 0.14 * math.cos(u * 3.4 - t * 0.7) + 0.07 * math.sin(u * 6.3 + t * 1.1);
  final d1 = v - wave1;
  final d2 = v - wave2;
  final band1 = math.exp(-18.0 * d1 * d1);
  final band2 = math.exp(-14.0 * d2 * d2);
  return (
    _toU8(bg.$1 + (primary.$1 * band1 + secondary.$1 * band2) * intensity),
    _toU8(bg.$2 + (primary.$2 * band1 + secondary.$2 * band2) * intensity),
    _toU8(bg.$3 + (primary.$3 * band1 + secondary.$3 * band2) * intensity),
    255,
  );
}

(int, int, int, int) _evalRippleWave(
  double u,
  double v,
  double time,
  (double, double, double) ca,
  (double, double, double) cb,
  double cx,
  double cy,
  double freq,
  double amp,
  double speed,
) {
  final dx = u - cx;
  final dy = v - cy;
  final dist = math.sqrt(dx * dx + dy * dy);
  final wave = 0.5 + 0.5 * math.sin(dist * freq - time * speed);
  final atten = math.exp(-dist * 2.5);
  final k = _clamp01(wave * atten * amp + (1.0 - atten) * 0.25);
  return (
    _toU8(ca.$1 + (cb.$1 - ca.$1) * k),
    _toU8(ca.$2 + (cb.$2 - ca.$2) * k),
    _toU8(ca.$3 + (cb.$3 - ca.$3) * k),
    255,
  );
}

(int, int, int, int) _evalNoiseGrain(
  double u,
  double v,
  double time,
  (double, double, double) tint,
  (double, double, double) bg,
  double amount,
  double scale,
) {
  final gx = (u * scale).floorToDouble();
  final gy = (v * scale).floorToDouble();
  final grain =
      0.5 + 0.5 * math.sin(gx * 12.9898 + gy * 78.233 + time * 1.7) * math.cos(gx * 37.719 - gy * 19.137);
  final k = _clamp01(grain * amount);
  return (
    _toU8(bg.$1 + (tint.$1 - bg.$1) * k),
    _toU8(bg.$2 + (tint.$2 - bg.$2) * k),
    _toU8(bg.$3 + (tint.$3 - bg.$3) * k),
    255,
  );
}

(int, int, int, int) _evalChromaticGlass(
  double u,
  double v,
  double t,
  (double, double, double) tint,
  double dispersion,
  double intensity,
) {
  final phase = (u * 0.7 + v * 0.5) * _tau + t;
  final disp = dispersion * math.pi;
  final iridR = 0.5 + 0.5 * math.sin(phase);
  final iridG = 0.5 + 0.5 * math.sin(phase + disp);
  final iridB = 0.5 + 0.5 * math.sin(phase + disp * 2.0);
  final minU = u < 1.0 - u ? u : 1.0 - u;
  final minV = v < 1.0 - v ? v : 1.0 - v;
  final edge = 1.0 - 4.0 * (minU < minV ? minU : minV);
  final sheen = _clamp01(edge) * 0.35 + 0.65 * (0.5 + 0.5 * math.cos((u - v) * 4.5 - t * 0.6));
  final mixK = intensity * 0.55;
  final add = sheen * intensity * 0.22;
  return (
    _toU8(tint.$1 + (iridR - tint.$1) * mixK + add),
    _toU8(tint.$2 + (iridG - tint.$2) * mixK + add),
    _toU8(tint.$3 + (iridB - tint.$3) * mixK + add),
    255,
  );
}

/// Maximum pixel count permitted in one CPU `renderShaderPresetRgba` allocation (`16384 * 16384`
/// capped well within 32-bit and JS 53-bit integer limits so `width * height * 4` never overflows).
const int _maxRenderPixels = 0x1FFFFFFF ~/ 4;

/// Renders [preset] into a tightly packed `width * height * 4` RGBA8 [Uint8List] using pixel
/// centers `((x + 0.5) / width, (y + 0.5) / height)`, hoisting uniform lookups out of the pixel
/// loop.
///
/// If [out] is provided, writes into it (returning `null` if `out.length < width * height * 4`).
/// Returns `null` when `width <= 0`, `height <= 0`, or `width * height * 4` would overflow.
Uint8List? renderShaderPresetRgba(
  int preset,
  int width,
  int height,
  double timeS, {
  NvShaderUniformsView? uniforms,
  NvShaderParamOverrides? overrides,
  Uint8List? out,
}) {
  if (width <= 0 || height <= 0 || width > _maxRenderPixels ~/ height) return null;
  final byteLen = width * height * 4;
  final buf = out ?? Uint8List(byteLen);
  if (buf.length < byteLen) return null;
  final time = sanitizeShaderF32(timeS), invW = 1.0 / width, invH = 1.0 / height;

  void fill((int, int, int, int) Function(double u, double v) eval) {
    var off = 0;
    for (var y = 0; y < height; y++) {
      final v = (y + 0.5) * invH;
      for (var x = 0; x < width; x++) {
        final px = eval((x + 0.5) * invW, v);
        buf[off++] = px.$1; buf[off++] = px.$2; buf[off++] = px.$3; buf[off++] = px.$4;
      }
    }
  }

  switch (preset) {
    case NvShaderPreset.meshGradient:
      final ca = _rgbOr(uniforms, overrides, NvShaderUniformKeys.colorA, _defMeshA);
      final cb = _rgbOr(uniforms, overrides, NvShaderUniformKeys.colorB, _defMeshB);
      final cc = _rgbOr(uniforms, overrides, NvShaderUniformKeys.colorC, _defMeshC);
      final cd = _rgbOr(uniforms, overrides, NvShaderUniformKeys.colorD, _defMeshD);
      final t = time * _floatOr(uniforms, overrides, NvShaderUniformKeys.speed, 1.0);
      fill((u, v) => _evalMeshGradient(u, v, t, ca, cb, cc, cd));
    case NvShaderPreset.auroraGlow:
      final primary = _rgbOr(uniforms, overrides, NvShaderUniformKeys.primary, _defAuroraPrimary);
      final secondary = _rgbOr(uniforms, overrides, NvShaderUniformKeys.secondary, _defAuroraSecondary);
      final bg = _rgbOr(uniforms, overrides, NvShaderUniformKeys.background, _defAuroraBg);
      final intensity = _clamp(_floatOr(uniforms, overrides, NvShaderUniformKeys.intensity, 0.85), 0.0, 2.0);
      final t = time * _floatOr(uniforms, overrides, NvShaderUniformKeys.speed, 1.0);
      fill((u, v) => _evalAuroraGlow(u, v, t, primary, secondary, bg, intensity));
    case NvShaderPreset.rippleWave:
      final ca = _rgbOr(uniforms, overrides, NvShaderUniformKeys.colorA, _defRippleA);
      final cb = _rgbOr(uniforms, overrides, NvShaderUniformKeys.colorB, _defRippleB);
      final center = _vec2Or(uniforms, overrides, NvShaderUniformKeys.center, (0.5, 0.5));
      final freq = _floatOr(uniforms, overrides, NvShaderUniformKeys.frequency, 18.0);
      final amp = _floatOr(uniforms, overrides, NvShaderUniformKeys.amplitude, 0.65);
      final speed = _floatOr(uniforms, overrides, NvShaderUniformKeys.speed, 2.5);
      fill((u, v) => _evalRippleWave(u, v, time, ca, cb, center.$1, center.$2, freq, amp, speed));
    case NvShaderPreset.noiseGrain:
      final tint = _rgbOr(uniforms, overrides, NvShaderUniformKeys.tint, _defNoiseTint);
      final bg = _rgbOr(uniforms, overrides, NvShaderUniformKeys.background, _defNoiseBg);
      final amount = _clamp01(_floatOr(uniforms, overrides, NvShaderUniformKeys.amount, 0.28));
      final rawScale = _floatOr(uniforms, overrides, NvShaderUniformKeys.scale, 64.0);
      final scale = rawScale < 1.0 ? 1.0 : rawScale;
      fill((u, v) => _evalNoiseGrain(u, v, time, tint, bg, amount, scale));
    case NvShaderPreset.chromaticGlass:
      final tint = _rgbOr(uniforms, overrides, NvShaderUniformKeys.tint, _defGlassTint);
      final dispersion = _floatOr(uniforms, overrides, NvShaderUniformKeys.dispersion, 0.25);
      final intensity = _clamp01(_floatOr(uniforms, overrides, NvShaderUniformKeys.intensity, 0.75));
      final t = time * _floatOr(uniforms, overrides, NvShaderUniformKeys.speed, 1.0);
      fill((u, v) => _evalChromaticGlass(u, v, t, tint, dispersion, intensity));
    default:
      for (var off = 0; off < byteLen; off += 4) {
        buf[off] = 15; buf[off + 1] = 23; buf[off + 2] = 42; buf[off + 3] = 255;
      }
  }
  return buf;
}
