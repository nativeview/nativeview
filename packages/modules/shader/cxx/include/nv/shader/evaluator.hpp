// Zero-alloc deterministic CPU preset evaluator & `nv.shader` table reader (`nv::shader_cxx`).
//
// Formulas match `packages/modules/shader/src/cpu.rs` and `presets.rs` bit-for-bit across all 5
// built-in presets (`MeshGradient`, `AuroraGlow`, `RippleWave`, `NoiseGrain`, `ChromaticGlass`)
// plus the `Custom` fallback.
#pragma once

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <limits>
#include <optional>
#include <span>

#include <nv/host/bound_table.hpp>
#include <nv/host/scene_reader.hpp>

#include "nv_shader_policy.generated.h"
#include "nv_shader_tables.generated.h"
#include "uniforms.hpp"

namespace nv::shader_cxx {

/// Flag bit requesting continuous animation (`iTime` advances each frame when not paused).
inline constexpr uint32_t kShaderFlagAnimate = NV_SHADER_FLAG_ANIMATE;
/// Flag bit clipping shader output to the node's bounds and `Visual::border_radius`.
inline constexpr uint32_t kShaderFlagClipToBounds = NV_SHADER_FLAG_CLIP_TO_BOUNDS;
/// Flag bit freezing `iTime` animation while preserving the last rendered timestamp.
inline constexpr uint32_t kShaderFlagPaused = NV_SHADER_FLAG_PAUSED;
/// Default `Shader::shader_flags` value: clipped to node bounds, static (`animate = false`).
inline constexpr uint32_t kShaderDefaultFlags = kShaderFlagClipToBounds;

/// Typed bitflag wrapper over `Shader::shader_flags`.
struct ShaderFlags {
  uint32_t bits = kShaderDefaultFlags;

  [[nodiscard]] constexpr bool animate() const noexcept { return (bits & kShaderFlagAnimate) != 0u; }
  [[nodiscard]] constexpr bool clip_to_bounds() const noexcept { return (bits & kShaderFlagClipToBounds) != 0u; }
  [[nodiscard]] constexpr bool paused() const noexcept { return (bits & kShaderFlagPaused) != 0u; }
  [[nodiscard]] constexpr bool is_running() const noexcept { return animate() && !paused(); }
  friend constexpr bool operator==(ShaderFlags, ShaderFlags) noexcept = default;
};

/// Built-in portable fragment shader preset or `Custom` user shader.
enum class ShaderPreset : uint8_t {
  Custom = NV_SHADER_PRESET_CUSTOM,
  MeshGradient = NV_SHADER_PRESET_MESH_GRADIENT,
  AuroraGlow = NV_SHADER_PRESET_AURORA_GLOW,
  RippleWave = NV_SHADER_PRESET_RIPPLE_WAVE,
  NoiseGrain = NV_SHADER_PRESET_NOISE_GRAIN,
  ChromaticGlass = NV_SHADER_PRESET_CHROMATIC_GLASS,
};

[[nodiscard]] constexpr ShaderPreset preset_from_u32(uint32_t raw) noexcept {
  switch (raw) {
    case NV_SHADER_PRESET_MESH_GRADIENT: return ShaderPreset::MeshGradient;
    case NV_SHADER_PRESET_AURORA_GLOW: return ShaderPreset::AuroraGlow;
    case NV_SHADER_PRESET_RIPPLE_WAVE: return ShaderPreset::RippleWave;
    case NV_SHADER_PRESET_NOISE_GRAIN: return ShaderPreset::NoiseGrain;
    case NV_SHADER_PRESET_CHROMATIC_GLASS: return ShaderPreset::ChromaticGlass;
    default: return ShaderPreset::Custom;
  }
}

/// Decoded `nv.shader` row reading `NV_TABLE_SHADER_*` field specs from `nv_shader_tables.generated.h`.
struct ShaderRow {
  ShaderPreset preset = ShaderPreset::MeshGradient;
  uint32_t source_id = 0u;
  uint32_t uniforms_id = 0u;
  float time_s = 0.0f;
  ShaderFlags flags{kShaderDefaultFlags};

  [[nodiscard]] static ShaderRow from_row_ref(const host::RowRef& r) noexcept {
    return ShaderRow{
        preset_from_u32(r.bits(NV_TABLE_SHADER_PRESET)),
        r.bits(NV_TABLE_SHADER_SOURCE),
        r.bits(NV_TABLE_SHADER_UNIFORMS),
        sanitize_f32(r.f32(NV_TABLE_SHADER_TIME_S)),
        ShaderFlags{r.bits(NV_TABLE_SHADER_SHADER_FLAGS)},
    };
  }

  [[nodiscard]] static std::optional<ShaderRow> from_table(const host::TableReader& table, uint32_t row) noexcept {
    const auto preset_raw = table.enum_value(row, NV_TABLE_SHADER_PRESET);
    if (!preset_raw) return std::nullopt;
    return ShaderRow{
        preset_from_u32(*preset_raw),
        table.resource(row, NV_TABLE_SHADER_SOURCE).value_or(0u),
        table.resource(row, NV_TABLE_SHADER_UNIFORMS).value_or(0u),
        sanitize_f32(table.f32(row, NV_TABLE_SHADER_TIME_S).value_or(0.0f)),
        ShaderFlags{table.u32(row, NV_TABLE_SHADER_SHADER_FLAGS).value_or(kShaderDefaultFlags)},
    };
  }
};

/// `nv.shader` bound to one acquired scene (absent until an app publishes a shader node).
class ShaderTable {
 public:
  void bind(const host::SceneReader& scene) noexcept { table_.bind(scene, NV_TABLE_SHADER_DESC); }
  [[nodiscard]] bool has(uint32_t index) const noexcept { return table_.has(index); }
  [[nodiscard]] ShaderRow at(uint32_t index) const noexcept { return ShaderRow::from_row_ref(table_.at(index)); }
  [[nodiscard]] const host::BoundTable& table() const noexcept { return table_; }

 private:
  host::BoundTable table_;
};

/// Precomputed `xxh64` uniform name hashes matching `packages/modules/shader/src/presets.rs`.
inline constexpr host::Key64 kUColorA = host::Key64::of("uColorA");
inline constexpr host::Key64 kUColorB = host::Key64::of("uColorB");
inline constexpr host::Key64 kUColorC = host::Key64::of("uColorC");
inline constexpr host::Key64 kUColorD = host::Key64::of("uColorD");
inline constexpr host::Key64 kUPrimary = host::Key64::of("uPrimary");
inline constexpr host::Key64 kUSecondary = host::Key64::of("uSecondary");
inline constexpr host::Key64 kUBackground = host::Key64::of("uBackground");
inline constexpr host::Key64 kUTint = host::Key64::of("uTint");
inline constexpr host::Key64 kUCenter = host::Key64::of("uCenter");
inline constexpr host::Key64 kUSpeed = host::Key64::of("uSpeed");
inline constexpr host::Key64 kUIntensity = host::Key64::of("uIntensity");
inline constexpr host::Key64 kUFrequency = host::Key64::of("uFrequency");
inline constexpr host::Key64 kUAmplitude = host::Key64::of("uAmplitude");
inline constexpr host::Key64 kUAmount = host::Key64::of("uAmount");
inline constexpr host::Key64 kUScale = host::Key64::of("uScale");
inline constexpr host::Key64 kUDispersion = host::Key64::of("uDispersion");

inline constexpr ColorRgba kDefaultMeshA = ColorRgba::rgb(37u, 99u, 235u);
inline constexpr ColorRgba kDefaultMeshB = ColorRgba::rgb(124u, 58u, 237u);
inline constexpr ColorRgba kDefaultMeshC = ColorRgba::rgb(14u, 165u, 233u);
inline constexpr ColorRgba kDefaultMeshD = ColorRgba::rgb(236u, 72u, 153u);

inline constexpr ColorRgba kDefaultAuroraPrimary = ColorRgba::rgb(34u, 211u, 238u);
inline constexpr ColorRgba kDefaultAuroraSecondary = ColorRgba::rgb(168u, 85u, 247u);
inline constexpr ColorRgba kDefaultAuroraBg = ColorRgba::rgb(9u, 13u, 28u);

inline constexpr ColorRgba kDefaultRippleA = ColorRgba::rgb(15u, 23u, 42u);
inline constexpr ColorRgba kDefaultRippleB = ColorRgba::rgb(56u, 189u, 248u);

inline constexpr ColorRgba kDefaultNoiseTint = ColorRgba::rgb(226u, 232u, 240u);
inline constexpr ColorRgba kDefaultNoiseBg = ColorRgba::rgb(24u, 24u, 32u);

inline constexpr ColorRgba kDefaultGlassTint = ColorRgba::rgb(30u, 41u, 59u);

namespace eval_detail {

inline constexpr float kPi = 3.14159265358979323846f;
inline constexpr float kTau = 6.28318530717958647692f;

[[nodiscard]] constexpr float clamp_f(float v, float lo, float hi) noexcept {
  return v < lo ? lo : (v > hi ? hi : v);
}

[[nodiscard]] constexpr std::array<float, 3> mix3(std::array<float, 3> a, std::array<float, 3> b, float t) noexcept {
  return {a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t};
}

[[nodiscard]] inline uint8_t to_u8(float v) noexcept {
  const float clamped = std::isfinite(v) ? clamp_f(v, 0.0f, 1.0f) : 0.0f;
  return static_cast<uint8_t>(clamped * 255.0f + 0.5f);
}

[[nodiscard]] inline std::array<float, 3> rgb_or(const ShaderUniformsView* uniforms, host::Key64 hash,
                                                 ColorRgba def) noexcept {
  const auto d = def.to_f32();
  const auto c = uniforms != nullptr ? uniforms->rgba_by_hash_or(hash, d) : d;
  return {c[0], c[1], c[2]};
}

[[nodiscard]] inline float float_or(const ShaderUniformsView* uniforms, host::Key64 hash, float def) noexcept {
  return uniforms != nullptr ? uniforms->float_by_hash_or(hash, def) : def;
}

[[nodiscard]] inline std::array<float, 2> vec2_or(const ShaderUniformsView* uniforms, host::Key64 hash,
                                                  std::array<float, 2> def) noexcept {
  return uniforms != nullptr ? uniforms->vec2_by_hash_or(hash, def) : def;
}

struct PresetContext {
  ShaderPreset preset = ShaderPreset::Custom;
  float time = 0.0f;
  std::array<float, 3> c0{};
  std::array<float, 3> c1{};
  std::array<float, 3> c2{};
  std::array<float, 3> c3{};
  std::array<float, 2> v0{};
  float p0 = 0.0f;
  float p1 = 0.0f;
  float p2 = 0.0f;

  [[nodiscard]] static PresetContext resolve(ShaderPreset preset, float time_s,
                                             const ShaderUniformsView* uniforms) noexcept {
    PresetContext ctx{};
    ctx.preset = preset;
    ctx.time = sanitize_f32(time_s);
    switch (preset) {
      case ShaderPreset::Custom:
        break;
      case ShaderPreset::MeshGradient:
        ctx.c0 = rgb_or(uniforms, kUColorA, kDefaultMeshA);
        ctx.c1 = rgb_or(uniforms, kUColorB, kDefaultMeshB);
        ctx.c2 = rgb_or(uniforms, kUColorC, kDefaultMeshC);
        ctx.c3 = rgb_or(uniforms, kUColorD, kDefaultMeshD);
        ctx.p0 = float_or(uniforms, kUSpeed, 1.0f);
        break;
      case ShaderPreset::AuroraGlow:
        ctx.c0 = rgb_or(uniforms, kUPrimary, kDefaultAuroraPrimary);
        ctx.c1 = rgb_or(uniforms, kUSecondary, kDefaultAuroraSecondary);
        ctx.c2 = rgb_or(uniforms, kUBackground, kDefaultAuroraBg);
        ctx.p0 = clamp_f(float_or(uniforms, kUIntensity, 0.85f), 0.0f, 2.0f);
        ctx.p1 = float_or(uniforms, kUSpeed, 1.0f);
        break;
      case ShaderPreset::RippleWave:
        ctx.c0 = rgb_or(uniforms, kUColorA, kDefaultRippleA);
        ctx.c1 = rgb_or(uniforms, kUColorB, kDefaultRippleB);
        ctx.v0 = vec2_or(uniforms, kUCenter, {0.5f, 0.5f});
        ctx.p0 = float_or(uniforms, kUFrequency, 18.0f);
        ctx.p1 = float_or(uniforms, kUAmplitude, 0.65f);
        ctx.p2 = float_or(uniforms, kUSpeed, 2.5f);
        break;
      case ShaderPreset::NoiseGrain:
        ctx.c0 = rgb_or(uniforms, kUTint, kDefaultNoiseTint);
        ctx.c1 = rgb_or(uniforms, kUBackground, kDefaultNoiseBg);
        ctx.p0 = clamp_f(float_or(uniforms, kUAmount, 0.28f), 0.0f, 1.0f);
        ctx.p1 = std::max(float_or(uniforms, kUScale, 64.0f), 1.0f);
        break;
      case ShaderPreset::ChromaticGlass:
        ctx.c0 = rgb_or(uniforms, kUTint, kDefaultGlassTint);
        ctx.p0 = float_or(uniforms, kUDispersion, 0.25f);
        ctx.p1 = clamp_f(float_or(uniforms, kUIntensity, 0.75f), 0.0f, 1.0f);
        ctx.p2 = float_or(uniforms, kUSpeed, 1.0f);
        break;
    }
    return ctx;
  }

  [[nodiscard]] std::array<uint8_t, 4> eval(float u_raw, float v_raw) const noexcept {
    const float u = sanitize_f32(u_raw);
    const float v = sanitize_f32(v_raw);
    std::array<float, 3> rgb{};
    switch (preset) {
      case ShaderPreset::Custom:
        return {15u, 23u, 42u, 255u};
      case ShaderPreset::MeshGradient: {
        const float t = time * p0;
        const float wx = clamp_f(u + 0.12f * std::sin(v * kPi + t), 0.0f, 1.0f);
        const float wy = clamp_f(v + 0.12f * std::cos(u * kPi - t * 0.8f), 0.0f, 1.0f);
        const float sx = wx * wx * (3.0f - 2.0f * wx);
        const float sy = wy * wy * (3.0f - 2.0f * wy);
        rgb = mix3(mix3(c0, c1, sx), mix3(c2, c3, sx), sy);
        break;
      }
      case ShaderPreset::AuroraGlow: {
        const float t = time * p1;
        const float wave1 = 0.35f + 0.16f * std::sin(u * 4.2f + t * 0.9f) + 0.08f * std::cos(u * 7.5f - t * 0.6f);
        const float wave2 = 0.62f + 0.14f * std::cos(u * 3.4f - t * 0.7f) + 0.07f * std::sin(u * 6.3f + t * 1.1f);
        const float d1 = v - wave1;
        const float d2 = v - wave2;
        const float band1 = std::exp(-18.0f * d1 * d1);
        const float band2 = std::exp(-14.0f * d2 * d2);
        rgb = {
            c2[0] + (c0[0] * band1 + c1[0] * band2) * p0,
            c2[1] + (c0[1] * band1 + c1[1] * band2) * p0,
            c2[2] + (c0[2] * band1 + c1[2] * band2) * p0,
        };
        break;
      }
      case ShaderPreset::RippleWave: {
        const float dx = u - v0[0];
        const float dy = v - v0[1];
        const float dist = std::sqrt(dx * dx + dy * dy);
        const float wave = 0.5f + 0.5f * std::sin(dist * p0 - time * p2);
        const float atten = std::exp(-dist * 2.5f);
        const float k = clamp_f(wave * atten * p1 + (1.0f - atten) * 0.25f, 0.0f, 1.0f);
        rgb = mix3(c0, c1, k);
        break;
      }
      case ShaderPreset::NoiseGrain: {
        const float gx = std::floor(u * p1);
        const float gy = std::floor(v * p1);
        const float grain = 0.5f + 0.5f * std::sin(gx * 12.9898f + gy * 78.233f + time * 1.7f) *
                                       std::cos(gx * 37.719f - gy * 19.137f);
        const float k = clamp_f(grain * p0, 0.0f, 1.0f);
        rgb = mix3(c1, c0, k);
        break;
      }
      case ShaderPreset::ChromaticGlass: {
        const float t = time * p2;
        const float phase = (u * 0.7f + v * 0.5f) * kTau + t;
        const float disp = p0 * kPi;
        const std::array<float, 3> irid = {
            0.5f + 0.5f * std::sin(phase),
            0.5f + 0.5f * std::sin(phase + disp),
            0.5f + 0.5f * std::sin(phase + disp * 2.0f),
        };
        const float edge = 1.0f - 4.0f * std::min(std::min(u, 1.0f - u), std::min(v, 1.0f - v));
        const float sheen =
            clamp_f(edge, 0.0f, 1.0f) * 0.35f + 0.65f * (0.5f + 0.5f * std::cos((u - v) * 4.5f - t * 0.6f));
        const std::array<float, 3> base = mix3(c0, irid, p1 * 0.55f);
        const float add = sheen * p1 * 0.22f;
        rgb = {base[0] + add, base[1] + add, base[2] + add};
        break;
      }
    }
    return {to_u8(rgb[0]), to_u8(rgb[1]), to_u8(rgb[2]), 255u};
  }
};

}  // namespace eval_detail

/// Zero-allocation deterministic CPU evaluator matching `nativeview_shader::eval_preset_rgba`.
[[nodiscard]] inline std::array<uint8_t, 4> eval_preset_rgba(
    ShaderPreset preset, float u, float v, float time_s,
    const ShaderUniformsView* uniforms = nullptr) noexcept {
  return eval_detail::PresetContext::resolve(preset, time_s, uniforms).eval(u, v);
}

/// Renders `preset` into a caller-supplied strided RGBA8 buffer (`stride_bytes >= width * 4`).
/// Uses pixel centers `((x + 0.5) / width, (y + 0.5) / height)` matching GPU/Skia rasterization.
[[nodiscard]] inline bool render_preset_rgba_strided(ShaderPreset preset, uint32_t width, uint32_t height,
                                                     float time_s, const ShaderUniformsView* uniforms,
                                                     uint8_t* dst, size_t stride_bytes) noexcept {
  if (dst == nullptr || width == 0u || height == 0u) return false;
  const size_t min_stride = static_cast<size_t>(width) * 4u;
  if (min_stride / 4u != width || stride_bytes < min_stride) return false;
  if (height > std::numeric_limits<size_t>::max() / stride_bytes) return false;

  const auto ctx = eval_detail::PresetContext::resolve(preset, time_s, uniforms);
  const float inv_w = 1.0f / static_cast<float>(width);
  const float inv_h = 1.0f / static_cast<float>(height);
  for (uint32_t y = 0u; y < height; ++y) {
    const float v = (static_cast<float>(y) + 0.5f) * inv_h;
    uint8_t* row = dst + static_cast<size_t>(y) * stride_bytes;
    for (uint32_t x = 0u; x < width; ++x) {
      const float u = (static_cast<float>(x) + 0.5f) * inv_w;
      const auto rgba = ctx.eval(u, v);
      const size_t off = static_cast<size_t>(x) * 4u;
      row[off + 0u] = rgba[0];
      row[off + 1u] = rgba[1];
      row[off + 2u] = rgba[2];
      row[off + 3u] = rgba[3];
    }
  }
  return true;
}

/// Renders `preset` into a tightly packed RGBA8 buffer (`out.size() >= width * height * 4`).
[[nodiscard]] inline bool render_preset_rgba_buffer(ShaderPreset preset, uint32_t width, uint32_t height,
                                                    float time_s, const ShaderUniformsView* uniforms,
                                                    std::span<uint8_t> out) noexcept {
  if (width == 0u || height == 0u) return false;
  const uint64_t pixels = static_cast<uint64_t>(width) * static_cast<uint64_t>(height);
  if (pixels > std::numeric_limits<size_t>::max() / 4u) return false;
  const size_t required = static_cast<size_t>(pixels) * 4u;
  if (out.size() < required) return false;
  return render_preset_rgba_strided(preset, width, height, time_s, uniforms, out.data(),
                                    static_cast<size_t>(width) * 4u);
}

/// Renders `preset` directly into native-endian `CAIRO_FORMAT_ARGB32` premultiplied pixels
/// (`(a << 24) | (r << 16) | (g << 8) | b`, BGRA in memory on little-endian hosts).
[[nodiscard]] inline bool render_preset_argb32_strided(ShaderPreset preset, uint32_t width, uint32_t height,
                                                       float time_s, const ShaderUniformsView* uniforms,
                                                       uint8_t* dst, size_t stride_bytes) noexcept {
  if (dst == nullptr || width == 0u || height == 0u) return false;
  const size_t min_stride = static_cast<size_t>(width) * 4u;
  if (min_stride / 4u != width || stride_bytes < min_stride) return false;
  if ((stride_bytes & 3u) != 0u || height > std::numeric_limits<size_t>::max() / stride_bytes) return false;

  const auto ctx = eval_detail::PresetContext::resolve(preset, time_s, uniforms);
  const float inv_w = 1.0f / static_cast<float>(width);
  const float inv_h = 1.0f / static_cast<float>(height);
  for (uint32_t y = 0u; y < height; ++y) {
    const float v = (static_cast<float>(y) + 0.5f) * inv_h;
    uint8_t* row = dst + static_cast<size_t>(y) * stride_bytes;
    for (uint32_t x = 0u; x < width; ++x) {
      const float u = (static_cast<float>(x) + 0.5f) * inv_w;
      const auto rgba = ctx.eval(u, v);
      // Output alpha is 255 (`eval` is opaque), so premultiplied RGB equals straight RGB.
      const uint32_t px = (static_cast<uint32_t>(rgba[3]) << 24u) | (static_cast<uint32_t>(rgba[0]) << 16u) |
                          (static_cast<uint32_t>(rgba[1]) << 8u) | static_cast<uint32_t>(rgba[2]);
      std::memcpy(row + static_cast<size_t>(x) * 4u, &px, sizeof(px));
    }
  }
  return true;
}

}  // namespace nv::shader_cxx
