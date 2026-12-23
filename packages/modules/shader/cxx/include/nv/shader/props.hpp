// Ergonomic standalone C++20 `nv.shader` props and CPU rendering helpers
// (zero `SceneReader` / `TableReader` dependency).
#pragma once

#include <nv/shader/evaluator.hpp>
#include <nv/shader/source.hpp>
#include <nv/shader/uniforms.hpp>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <optional>
#include <span>
#include <vector>

namespace nv::shader_cxx {

struct ShaderProps {
  ShaderPreset preset = ShaderPreset::MeshGradient;
  std::vector<uint8_t> source_bytes{};
  std::vector<uint8_t> uniforms_bytes{};
  float time_s = 0.0f;
  bool animate = false;
  bool paused = false;
  bool clip_to_bounds = true;
  float corner_radius = 0.0f;
  bool continuous_corners = false;

  [[nodiscard]] bool is_running() const noexcept { return animate && !paused; }

  [[nodiscard]] std::optional<ShaderSourceView> decoded_source() const noexcept {
    if (source_bytes.empty()) return std::nullopt;
    return ShaderSourceView::decode(source_bytes);
  }

  [[nodiscard]] std::optional<ShaderUniformsView> decoded_uniforms() const noexcept {
    if (uniforms_bytes.empty()) return std::nullopt;
    return ShaderUniformsView::decode(uniforms_bytes);
  }

  [[nodiscard]] float clamped_radius(float width, float height) const noexcept {
    if (!clip_to_bounds || !std::isfinite(corner_radius) || corner_radius <= 0.0f) return 0.0f;
    if (!std::isfinite(width) || !std::isfinite(height) || width <= 0.0f || height <= 0.0f) return 0.0f;
    return std::min(corner_radius, 0.5f * std::min(width, height));
  }
};

/// Evaluates `props` on CPU into a tightly packed RGBA8 buffer (`width * height * 4` bytes).
[[nodiscard]] inline bool render_shader_rgba(const ShaderProps& props, uint32_t width, uint32_t height,
                                             std::span<uint8_t> out_rgba, float time_override = -1.0f) noexcept {
  if (width == 0u || height == 0u) return false;
  const size_t stride = static_cast<size_t>(width) * 4u;
  if (out_rgba.size() < stride * static_cast<size_t>(height)) return false;
  const auto uniforms = props.decoded_uniforms();
  const float t = time_override >= 0.0f ? sanitize_f32(time_override) : sanitize_f32(props.time_s);
  return render_preset_rgba_strided(props.preset, width, height, t, uniforms ? &*uniforms : nullptr,
                                    out_rgba.data(), stride);
}

/// Evaluates `props` on CPU into a premultiplied ARGB32 (LE BGRA8) buffer (`stride * height` bytes).
[[nodiscard]] inline bool render_shader_argb32(const ShaderProps& props, uint32_t width, uint32_t height,
                                               uint8_t* out_argb32, size_t stride_bytes,
                                               float time_override = -1.0f) noexcept {
  if (width == 0u || height == 0u || out_argb32 == nullptr) return false;
  const auto uniforms = props.decoded_uniforms();
  const float t = time_override >= 0.0f ? sanitize_f32(time_override) : sanitize_f32(props.time_s);
  return render_preset_argb32_strided(props.preset, width, height, t, uniforms ? &*uniforms : nullptr,
                                      out_argb32, stride_bytes);
}

}  // namespace nv::shader_cxx
