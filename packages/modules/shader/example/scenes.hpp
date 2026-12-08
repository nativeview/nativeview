// Shared C++20 shader presets, uniform encoder, scene session, and pixel checks for Qt 6 and GTK4 showcases.
#pragma once

#include "../cxx/tests/scene_helper.hpp"

#include <nv/host/api.h>
#include <nv/host/xxh64.hpp>
#include <nv/shader/paint_state.hpp>
#include <nv/shader/uniforms.hpp>

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <iomanip>
#include <sstream>
#include <span>
#include <string>
#include <string_view>
#include <vector>

namespace nv::shader_cxx::showcase {

inline constexpr float kStageWidth = 440.0f;
inline constexpr float kStageHeight = 260.0f;
inline constexpr float kCornerRadius = 24.0f;

inline constexpr std::array<ShaderPreset, 5> kAllPresets = {
    ShaderPreset::MeshGradient,
    ShaderPreset::AuroraGlow,
    ShaderPreset::RippleWave,
    ShaderPreset::NoiseGrain,
    ShaderPreset::ChromaticGlass,
};

inline constexpr const char* preset_label(ShaderPreset preset) noexcept {
  switch (preset) {
    case ShaderPreset::MeshGradient: return "MeshGradient";
    case ShaderPreset::AuroraGlow: return "AuroraGlow";
    case ShaderPreset::RippleWave: return "RippleWave";
    case ShaderPreset::NoiseGrain: return "NoiseGrain";
    case ShaderPreset::ChromaticGlass: return "ChromaticGlass";
    case ShaderPreset::Custom: return "Custom";
  }
  return "MeshGradient";
}

enum class ShaderPalette : uint8_t {
  Oceanic = 0,
  Sunset = 1,
  Emerald = 2,
};

inline constexpr std::array<ShaderPalette, 3> kAllPalettes = {
    ShaderPalette::Oceanic,
    ShaderPalette::Sunset,
    ShaderPalette::Emerald,
};

inline constexpr const char* palette_label(ShaderPalette palette) noexcept {
  switch (palette) {
    case ShaderPalette::Oceanic: return "Oceanic";
    case ShaderPalette::Sunset: return "Sunset";
    case ShaderPalette::Emerald: return "Emerald";
  }
  return "Oceanic";
}

struct PaletteColors {
  ColorRgba a;
  ColorRgba b;
  ColorRgba c;
  ColorRgba d;
  ColorRgba bg;
};

inline constexpr PaletteColors palette_colors(ShaderPalette palette) noexcept {
  switch (palette) {
    case ShaderPalette::Oceanic:
      return PaletteColors{
          ColorRgba::rgb(14, 165, 233),
          ColorRgba::rgb(99, 102, 241),
          ColorRgba::rgb(236, 72, 153),
          ColorRgba::rgb(15, 23, 42),
          ColorRgba::rgb(11, 17, 32),
      };
    case ShaderPalette::Sunset:
      return PaletteColors{
          ColorRgba::rgb(249, 115, 22),
          ColorRgba::rgb(239, 68, 68),
          ColorRgba::rgb(168, 85, 247),
          ColorRgba::rgb(30, 27, 75),
          ColorRgba::rgb(24, 15, 34),
      };
    case ShaderPalette::Emerald:
      return PaletteColors{
          ColorRgba::rgb(16, 185, 129),
          ColorRgba::rgb(6, 182, 212),
          ColorRgba::rgb(132, 204, 22),
          ColorRgba::rgb(6, 78, 59),
          ColorRgba::rgb(5, 26, 22),
      };
  }
  return palette_colors(ShaderPalette::Oceanic);
}

inline constexpr const char* corner_curve_label(uint8_t curve) noexcept {
  return curve == NV_CORNER_CURVE_CONTINUOUS ? "Continuous" : "Circular";
}

struct SceneParams {
  ShaderPreset preset = ShaderPreset::MeshGradient;
  ShaderPalette palette = ShaderPalette::Oceanic;
  float time_s = 0.75f;
  bool animate = false;
  bool clip_to_bounds = true;
  uint8_t corner_curve = NV_CORNER_CURVE_CONTINUOUS;
  float border_radius = kCornerRadius;
};

/// Canonical flat-word `nv.res.shader_uniforms` encoder matching `ShaderUniformsView::decode`.
class ShaderUniformsEncoder {
 public:
  void set_float(std::string_view name, float value) {
    entries_.push_back(Entry{uniform_name_hash(name), std::string(name), ShaderUniformValue::make_float(value)});
  }

  void set_color(std::string_view name, ColorRgba color) {
    entries_.push_back(Entry{uniform_name_hash(name), std::string(name), ShaderUniformValue::make_color(color)});
  }

  std::vector<uint8_t> finish() {
    std::sort(entries_.begin(), entries_.end(), [](const Entry& lhs, const Entry& rhs) {
      if (lhs.hash.value != rhs.hash.value) return lhs.hash.value < rhs.hash.value;
      return lhs.name < rhs.name;
    });

    std::vector<uint8_t> out;
    out.reserve(12u + entries_.size() * 32u);
    push_u32(out, 0u);  // content_hash_lo
    push_u32(out, 0u);  // content_hash_hi
    push_u32(out, static_cast<uint32_t>(entries_.size()));

    for (const Entry& e : entries_) {
      push_u32(out, e.hash.lo());
      push_u32(out, e.hash.hi());
      push_u32(out, static_cast<uint32_t>(e.value.type));
      if (e.value.type == UniformType::Float) {
        push_u32(out, std::bit_cast<uint32_t>(sanitize_f32(e.value.f[0])));
      } else if (e.value.type == UniformType::Color) {
        push_u32(out, e.value.color.pack_le());
      }
      push_u32(out, static_cast<uint32_t>(e.name.size()));
      out.insert(out.end(), e.name.begin(), e.name.end());
      while ((out.size() & 3u) != 0u) out.push_back(0u);
    }

    const uint64_t digest = host::xxh64(std::span<const uint8_t>(out).subspan(8u), kUniformsKind.value);
    nv_store_u32_le(out.data() + 0u, static_cast<uint32_t>(digest & 0xFFFFFFFFULL));
    nv_store_u32_le(out.data() + 4u, static_cast<uint32_t>(digest >> 32u));
    return out;
  }

 private:
  struct Entry {
    host::Key64 hash{};
    std::string name;
    ShaderUniformValue value{};
  };

  static void push_u32(std::vector<uint8_t>& out, uint32_t v) {
    const size_t off = out.size();
    out.resize(off + 4u);
    nv_store_u32_le(out.data() + off, v);
  }

  std::vector<Entry> entries_;
};

inline std::vector<uint8_t> build_preset_uniforms(ShaderPreset preset, ShaderPalette palette) {
  const PaletteColors c = palette_colors(palette);
  ShaderUniformsEncoder enc;
  switch (preset) {
    case ShaderPreset::MeshGradient:
      enc.set_color("uColorA", c.a);
      enc.set_color("uColorB", c.b);
      enc.set_color("uColorC", c.c);
      enc.set_color("uColorD", c.d);
      enc.set_float("uSpeed", 1.0f);
      break;
    case ShaderPreset::AuroraGlow:
      enc.set_color("uPrimary", c.a);
      enc.set_color("uSecondary", c.c);
      enc.set_color("uBackground", c.bg);
      enc.set_float("uIntensity", 1.0f);
      enc.set_float("uSpeed", 1.1f);
      break;
    case ShaderPreset::RippleWave:
      enc.set_color("uColorA", c.a);
      enc.set_color("uColorB", c.d);
      enc.set_float("uAmplitude", 0.28f);
      enc.set_float("uFrequency", 18.0f);
      enc.set_float("uSpeed", 2.4f);
      break;
    case ShaderPreset::NoiseGrain:
      enc.set_color("uTint", c.b);
      enc.set_color("uBackground", c.bg);
      enc.set_float("uAmount", 0.26f);
      enc.set_float("uScale", 4.0f);
      break;
    case ShaderPreset::ChromaticGlass:
    case ShaderPreset::Custom:
      enc.set_color("uTint", c.a);
      enc.set_float("uDispersion", 0.03f);
      enc.set_float("uIntensity", 1.0f);
      enc.set_float("uSpeed", 1.0f);
      break;
  }
  return enc.finish();
}

/// Manages one live shader node backed by `ShaderSceneFixture` and syncs any desktop `PaintComponent`.
class ShaderShowcaseSession {
 public:
  ShaderShowcaseSession() {
    node_id_ = fixture_.add_shader_node(nv::shader_test::ShaderNodeSpec{});
  }

  [[nodiscard]] uint32_t node_id() const noexcept { return node_id_; }

  template <class Component>
  bool sync(Component& comp, const SceneParams& params, bool full = false) {
    const std::vector<uint8_t> uniforms = build_preset_uniforms(params.preset, params.palette);
    if (!ShaderUniformsView::decode(uniforms).has_value()) {
      return false;
    }
    const uint32_t res_id = next_resource_id_++;
    fixture_.set_resource(res_id, kUniformsKind, uniforms);

    uint32_t flags = 0u;
    if (params.clip_to_bounds) flags |= kShaderFlagClipToBounds;
    if (params.animate) flags |= kShaderFlagAnimate;

    fixture_.set_shader_node(node_id_, nv::shader_test::ShaderNodeSpec{
                                           .preset = params.preset,
                                           .source_id = 0u,
                                           .uniforms_id = res_id,
                                           .time_s = params.time_s,
                                           .flags = flags,
                                           .border_radius = params.clip_to_bounds ? params.border_radius : 0.0f,
                                           .corner_curve = params.corner_curve,
                                       });

    const auto reader = fixture_.open_scene(frame_id_++);
    host::SceneTables tables;
    tables.bind(reader);
    const auto tbl = reader.find_table(host::Key64{NV_TABLE_SHADER_DESC.key});
    if (!tbl) return false;
    host::ResourceUsers res_users;
    host::ResourceBinder binder(res_users, static_cast<uint16_t>(tbl->slot()));
    const host::PaintInvalidator invalidator{nullptr, nullptr};
    const std::array<uint32_t, 1> dirty = {node_id_};
    comp.prepare_batch(reader, tables, *tbl, dirty, {}, dirty, binder, fixture_.resource_lookup(), invalidator, full);
    return true;
  }

 private:
  nv::shader_test::ShaderSceneFixture fixture_;
  uint32_t node_id_ = 0u;
  uint32_t next_resource_id_ = 1u;
  uint64_t frame_id_ = 1u;
};

inline std::string format_status(const SceneParams& params, size_t cached_surfaces, size_t cached_bytes) {
  std::ostringstream oss;
  oss << "Preset: " << preset_label(params.preset)
      << " | Palette: " << palette_label(params.palette)
      << " | iTime: " << std::fixed << std::setprecision(2) << params.time_s << "s"
      << (params.animate ? " (anim)" : "")
      << " | Clip: " << (params.clip_to_bounds ? corner_curve_label(params.corner_curve) : "OFF")
      << " | Cache: " << cached_surfaces << " surfaces (" << (cached_bytes / 1024u) << " KiB)";
  return oss.str();
}

inline size_t count_non_zero_bytes(std::span<const uint8_t> rgba) noexcept {
  size_t count = 0u;
  for (uint8_t b : rgba) {
    if (b != 0u) ++count;
  }
  return count;
}

inline size_t count_differing_pixels(std::span<const uint8_t> a, std::span<const uint8_t> b) noexcept {
  const size_t n = std::min(a.size(), b.size()) / 4u;
  size_t diff = 0u;
  for (size_t i = 0u; i < n; ++i) {
    const size_t o = i * 4u;
    if (a[o] != b[o] || a[o + 1u] != b[o + 1u] || a[o + 2u] != b[o + 2u] || a[o + 3u] != b[o + 3u]) {
      ++diff;
    }
  }
  return diff;
}

}  // namespace nv::shader_cxx::showcase
