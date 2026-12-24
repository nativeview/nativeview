// Shared C++20 `nv.glass` table decoder, optical parameter resolver, SDF lens-displacement bitmap
// generator, and per-node `GlassPaintState` used by Windows Direct2D, GTK4, and Qt 6 leaves.
#pragma once

#include <nv/glass/nv_glass_displacement_policy.generated.h>
#include <nv/glass/nv_glass_lens_policy.generated.h>
#include <nv/glass/nv_glass_optics_policy.generated.h>
#include <nv/glass/nv_glass_policy.generated.h>
#include <nv/glass/nv_glass_tables.generated.h>
#include <nv/generated/nv_tables.generated.h>
#include <nv/host/component_registry.hpp>
#include <nv/host/scene_reader.hpp>
#include <nv/host/table_reader.hpp>
#include <nv/paint_helpers.hpp>

#include <algorithm>
#include <bit>
#include <cmath>
#include <cstdint>
#include <optional>
#include <span>
#include <unordered_map>

namespace nv::glass_cxx {

enum class GlassVariant : uint8_t {
  Regular = NV_GLASS_VARIANT_REGULAR,
  Clear = NV_GLASS_VARIANT_CLEAR,
  Tinted = NV_GLASS_VARIANT_TINTED,
  Container = NV_GLASS_VARIANT_CONTAINER,
};

[[nodiscard]] inline GlassVariant decode_variant(uint32_t raw) noexcept {
  switch (raw) {
    case NV_GLASS_VARIANT_REGULAR: return GlassVariant::Regular;
    case NV_GLASS_VARIANT_CLEAR: return GlassVariant::Clear;
    case NV_GLASS_VARIANT_TINTED: return GlassVariant::Tinted;
    case NV_GLASS_VARIANT_CONTAINER: return GlassVariant::Container;
    default: return GlassVariant::Regular;
  }
}

[[nodiscard]] inline float sanitize_unit(float value, float fallback) noexcept {
  if (!std::isfinite(value) || value < 0.0f) return fallback;
  return std::clamp(value, 0.0f, 1.0f);
}

[[nodiscard]] inline float sanitize_merge_spacing(float spacing) noexcept {
  if (!std::isfinite(spacing) || spacing < 0.0f) {
    return static_cast<float>(NV_GLASS_DEFAULT_MERGE_SPACING_PX);
  }
  return std::clamp(spacing, 0.0f, static_cast<float>(NV_GLASS_MAX_MERGE_SPACING_PX));
}

[[nodiscard]] inline float clamp_corner_radius(float radius, float width, float height) noexcept {
  if (!std::isfinite(radius) || radius <= 0.0f) return 0.0f;
  if (!std::isfinite(width) || !std::isfinite(height) || width <= 0.0f || height <= 0.0f) return 0.0f;
  return std::min(radius, 0.5f * std::min(width, height));
}

struct GlassOptics {
  float blur_sigma = 0.0f;
  float saturation = 1.0f;
  float refraction = 0.0f;
  float displacement_px = 0.0f;
  float specular = 0.0f;
  float base_tint_alpha = 0.0f;
};

[[nodiscard]] inline GlassOptics resolve_optics(GlassVariant variant, float ref_override,
                                                float spec_override, bool interactive) noexcept {
  GlassOptics out{};
  if (variant == GlassVariant::Container) return out;
  float def_blur = static_cast<float>(NV_GLASS_REGULAR_BLUR_PX);
  float def_sat = static_cast<float>(NV_GLASS_REGULAR_SATURATION_PCT) / 100.0f;
  float def_ref = static_cast<float>(NV_GLASS_REGULAR_REFRACTION_PCT) / 100.0f;
  float def_spec = static_cast<float>(NV_GLASS_REGULAR_SPECULAR_PCT) / 100.0f;
  float def_wash = 0.14f;
  if (variant == GlassVariant::Clear) {
    def_blur = static_cast<float>(NV_GLASS_CLEAR_BLUR_PX);
    def_sat = static_cast<float>(NV_GLASS_CLEAR_SATURATION_PCT) / 100.0f;
    def_ref = static_cast<float>(NV_GLASS_CLEAR_REFRACTION_PCT) / 100.0f;
    def_spec = static_cast<float>(NV_GLASS_CLEAR_SPECULAR_PCT) / 100.0f;
    def_wash = 0.06f;
  } else if (variant == GlassVariant::Tinted) {
    def_blur = static_cast<float>(NV_GLASS_TINTED_BLUR_PX);
    def_sat = static_cast<float>(NV_GLASS_TINTED_SATURATION_PCT) / 100.0f;
    def_ref = static_cast<float>(NV_GLASS_TINTED_REFRACTION_PCT) / 100.0f;
    def_spec = static_cast<float>(NV_GLASS_TINTED_SPECULAR_PCT) / 100.0f;
    def_wash = 0.26f;
  }
  out.blur_sigma = def_blur;
  out.saturation = def_sat;
  out.refraction = sanitize_unit(ref_override, def_ref);
  out.displacement_px = out.refraction * static_cast<float>(NV_GLASS_MAX_DISPLACEMENT_PX);
  out.specular = std::min(1.0f, sanitize_unit(spec_override, def_spec) + (interactive ? 0.10f : 0.0f));
  out.base_tint_alpha = def_wash;
  return out;
}

/// Signed distance to a rounded rectangle centered at the origin.
[[nodiscard]] inline float sd_rounded_box(float px, float py, float hw, float hh, float r) noexcept {
  const float cr = std::clamp(r, 0.0f, std::min(hw, hh));
  const float qx = std::fabs(px) - (hw - cr);
  const float qy = std::fabs(py) - (hh - cr);
  const float ox = std::max(qx, 0.0f);
  const float oy = std::max(qy, 0.0f);
  return std::hypot(ox, oy) + std::min(std::max(qx, qy), 0.0f) - cr;
}

/// Fills a `BGRA8` lens displacement normal map (`map_w * map_h * 4` bytes) for Direct2D
/// `CLSID_D2D1DisplacementMap` (`R` = X displacement, `G` = Y displacement, `128` = neutral).
inline void fill_lens_displacement_bgra(uint32_t map_w, uint32_t map_h, float box_w, float box_h,
                                        float radius, float refraction, std::span<uint8_t> out) noexcept {
  if (map_w == 0u || map_h == 0u || box_w <= 0.0f || box_h <= 0.0f) return;
  const size_t needed = size_t(map_w) * size_t(map_h) * 4u;
  if (out.size() < needed) return;
  const float hw = 0.5f * box_w;
  const float hh = 0.5f * box_h;
  const float bevel = std::max(1.0f, std::min(static_cast<float>(NV_GLASS_LENS_BEVEL_HEIGHT_PX), 0.48f * std::min(hw, hh)));
  const float sx = box_w / static_cast<float>(map_w);
  const float sy = box_h / static_cast<float>(map_h);
  for (uint32_t y = 0; y < map_h; ++y) {
    const float py = (static_cast<float>(y) + 0.5f) * sy - hh;
    for (uint32_t x = 0; x < map_w; ++x) {
      const float px = (static_cast<float>(x) + 0.5f) * sx - hw;
      const float d = sd_rounded_box(px, py, hw, hh, radius);
      float dx = 0.0f;
      float dy = 0.0f;
      if (d < 0.0f && refraction > 0.0f) {
        const float edge_t = std::clamp(1.0f - (-d / bevel), 0.0f, 1.0f);
        if (edge_t > 0.0f) {
          constexpr float kEps = 0.75f;
          const float gx = sd_rounded_box(px + kEps, py, hw, hh, radius) - sd_rounded_box(px - kEps, py, hw, hh, radius);
          const float gy = sd_rounded_box(px, py + kEps, hw, hh, radius) - sd_rounded_box(px, py - kEps, hw, hh, radius);
          const float len = std::hypot(gx, gy);
          if (len > 1e-5f) {
            const float dome = edge_t * edge_t * (3.0f - 2.0f * edge_t);
            const float mag = std::clamp(dome * 0.88f * refraction, 0.0f, 1.0f);
            dx = -(gx / len) * mag;
            dy = -(gy / len) * mag;
          }
        }
      }
      const size_t idx = (size_t(y) * size_t(map_w) + size_t(x)) * 4u;
      const uint8_t rx = static_cast<uint8_t>(std::clamp(std::lround(128.0f + dx * 127.0f), 0L, 255L));
      const uint8_t gy_u8 = static_cast<uint8_t>(std::clamp(std::lround(128.0f + dy * 127.0f), 0L, 255L));
      out[idx + 0u] = 128u;  // B
      out[idx + 1u] = gy_u8; // G = Y displacement
      out[idx + 2u] = rx;    // R = X displacement
      out[idx + 3u] = 255u;  // A
    }
  }
}

struct GlassRow {
  GlassVariant variant = GlassVariant::Regular;
  uint8_t glass_flags = 0u;
  std::optional<host::Rgba> tint;
  float refraction = -1.0f;
  float specular = -1.0f;
  float corner_radius = -1.0f;
  uint32_t merge_group = 0u;
  float merge_spacing = static_cast<float>(NV_GLASS_DEFAULT_MERGE_SPACING_PX);

  [[nodiscard]] bool interactive() const noexcept { return (glass_flags & NV_GLASS_FLAG_INTERACTIVE) != 0u; }
  [[nodiscard]] bool force_continuous() const noexcept { return (glass_flags & NV_GLASS_FLAG_CONTINUOUS_CORNERS) != 0u; }
  [[nodiscard]] bool is_container() const noexcept { return variant == GlassVariant::Container; }

  [[nodiscard]] GlassOptics optics() const noexcept {
    return resolve_optics(variant, refraction, specular, interactive());
  }

  [[nodiscard]] std::optional<host::Rgba> effective_tint() const noexcept {
    if (tint.has_value() && tint->a() > 0u) return tint;
    if (variant == GlassVariant::Tinted) return host::Rgba{0x40F9F5F1u}; // rgba(241,245,249,64)
    return std::nullopt;
  }

  [[nodiscard]] bool operator==(const GlassRow& o) const noexcept {
    return variant == o.variant && glass_flags == o.glass_flags &&
           tint.has_value() == o.tint.has_value() && (!tint.has_value() || tint->packed == o.tint->packed) &&
           std::bit_cast<uint32_t>(refraction) == std::bit_cast<uint32_t>(o.refraction) &&
           std::bit_cast<uint32_t>(specular) == std::bit_cast<uint32_t>(o.specular) &&
           std::bit_cast<uint32_t>(corner_radius) == std::bit_cast<uint32_t>(o.corner_radius) &&
           merge_group == o.merge_group &&
           std::bit_cast<uint32_t>(merge_spacing) == std::bit_cast<uint32_t>(o.merge_spacing);
  }

  [[nodiscard]] static std::optional<GlassRow> from_table(const host::TableReader& table, uint32_t row_index) noexcept {
    if (row_index >= table.row_count()) return std::nullopt;
    GlassRow out;
    out.variant = decode_variant(table.enum_value(row_index, NV_TABLE_GLASS_VARIANT).value_or(NV_GLASS_VARIANT_REGULAR));
    out.glass_flags = static_cast<uint8_t>(table.u32(row_index, NV_TABLE_GLASS_GLASS_FLAGS).value_or(0u));
    out.tint = table.color(row_index, NV_TABLE_GLASS_TINT);
    out.refraction = table.f32(row_index, NV_TABLE_GLASS_REFRACTION).value_or(-1.0f);
    out.specular = table.f32(row_index, NV_TABLE_GLASS_SPECULAR).value_or(-1.0f);
    out.corner_radius = table.f32(row_index, NV_TABLE_GLASS_CORNER_RADIUS).value_or(-1.0f);
    out.merge_group = table.u32(row_index, NV_TABLE_GLASS_MERGE_GROUP).value_or(0u);
    out.merge_spacing = sanitize_merge_spacing(table.f32(row_index, NV_TABLE_GLASS_MERGE_SPACING).value_or(-1.0f));
    return out;
  }
};

struct GlassSurfaceState {
  GlassRow row{};
  float visual_radius = 0.0f;
  uint8_t corner_curve = NV_CORNER_CURVE_CIRCULAR;
  float opacity = 1.0f;
  bool visible = true;

  [[nodiscard]] float clamped_radius(float width, float height) const noexcept {
    const float raw = (std::isfinite(row.corner_radius) && row.corner_radius >= 0.0f) ? row.corner_radius : visual_radius;
    return clamp_corner_radius(raw, width, height);
  }

  [[nodiscard]] bool is_continuous_corners() const noexcept {
    return row.force_continuous() || corner_curve == NV_CORNER_CURVE_CONTINUOUS;
  }

  [[nodiscard]] bool has_effect() const noexcept {
    return visible && opacity > 0.001f && !row.is_container();
  }

  [[nodiscard]] bool operator==(const GlassSurfaceState& o) const noexcept {
    return row == o.row &&
           std::bit_cast<uint32_t>(visual_radius) == std::bit_cast<uint32_t>(o.visual_radius) &&
           corner_curve == o.corner_curve &&
           std::bit_cast<uint32_t>(opacity) == std::bit_cast<uint32_t>(o.opacity) &&
           visible == o.visible;
  }

  [[nodiscard]] static std::optional<GlassSurfaceState> read_node(const host::SceneReader& scene,
                                                                  const host::SceneTables& tables,
                                                                  const host::TableReader& glass_table,
                                                                  uint32_t node_index,
                                                                  uint32_t row_index) noexcept {
    const auto decoded = GlassRow::from_table(glass_table, row_index);
    if (!decoded) return std::nullopt;
    GlassSurfaceState out;
    out.row = *decoded;
    if (const NvNodeRow* node_row = scene.row(node_index)) {
      if (const host::RowRef vr = tables.visual.at(node_index, *node_row); vr.present()) {
        const float br = vr.f32(NV_TABLE_VISUAL_BORDER_RADIUS);
        out.visual_radius = (std::isfinite(br) && br > 0.0f) ? br : 0.0f;
        out.corner_curve = static_cast<uint8_t>(vr.bits(NV_TABLE_VISUAL_CORNER_CURVE));
        const float op = vr.f32(NV_TABLE_VISUAL_OPACITY);
        out.opacity = std::isfinite(op) ? std::clamp(op, 0.0f, 1.0f) : 1.0f;
        out.visible = vr.bits(NV_TABLE_VISUAL_VISIBILITY) != NV_VISIBILITY_HIDDEN;
      }
    }
    return out;
  }
};

/// Ergonomic standalone Liquid Glass parameters for C++20 widgets and renderers
/// (zero `SceneReader` / `TableReader` dependency).
struct GlassProps {
  GlassVariant variant = GlassVariant::Regular;
  std::optional<host::Rgba> tint;
  float corner_radius = 16.0f;
  bool continuous_corners = true;
  float refraction = -1.0f;
  float specular = -1.0f;
  bool interactive = false;
  uint32_t merge_group = 0u;
  float merge_spacing = static_cast<float>(NV_GLASS_DEFAULT_MERGE_SPACING_PX);
  float opacity = 1.0f;
  bool visible = true;

  [[nodiscard]] GlassSurfaceState to_surface_state() const noexcept {
    GlassSurfaceState out{};
    out.row.variant = variant;
    uint8_t flags = 0u;
    if (interactive) flags |= static_cast<uint8_t>(NV_GLASS_FLAG_INTERACTIVE);
    if (continuous_corners) flags |= static_cast<uint8_t>(NV_GLASS_FLAG_CONTINUOUS_CORNERS);
    out.row.glass_flags = flags;
    out.row.tint = tint;
    out.row.refraction = refraction;
    out.row.specular = specular;
    out.row.corner_radius = corner_radius;
    out.row.merge_group = merge_group;
    out.row.merge_spacing = sanitize_merge_spacing(merge_spacing);
    out.visual_radius = (std::isfinite(corner_radius) && corner_radius > 0.0f) ? corner_radius : 0.0f;
    out.corner_curve = continuous_corners ? NV_CORNER_CURVE_CONTINUOUS : NV_CORNER_CURVE_CIRCULAR;
    out.opacity = std::isfinite(opacity) ? std::clamp(opacity, 0.0f, 1.0f) : 1.0f;
    out.visible = visible;
    return out;
  }
};

class GlassPaintState {
 public:
  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::PaintInvalidator invalidator, bool full) {
    const auto drop_owner = [&](uint32_t nid) {
      if (entries_.erase(nid) > 0u) invalidator.invalidate(nid);
    };
    host::prune_detached_owners(scene, table, entries_, detached_owners, full, drop_owner);
    const auto sync_owner = [&](uint32_t nid, bool) {
      const uint32_t idx = host::node_index(nid);
      const auto row_idx =
          (scene.is_live(idx) && scene.node_id(idx) == nid) ? table.row_of_node(idx) : std::nullopt;
      if (!row_idx) { drop_owner(nid); return; }
      const auto next = GlassSurfaceState::read_node(scene, tables, table, idx, *row_idx);
      if (!next) { drop_owner(nid); return; }
      auto [it, inserted] = entries_.try_emplace(nid, *next);
      if (inserted || !(it->second == *next)) {
        it->second = *next;
        invalidator.invalidate(nid);
      }
    };
    host::for_each_unique_owner(dirty_owners, resource_dirty_owners, full, sync_owner);
  }

  [[nodiscard]] const GlassSurfaceState* find(uint32_t node_id) const noexcept {
    const auto it = entries_.find(node_id);
    return it == entries_.end() ? nullptr : &it->second;
  }

  [[nodiscard]] size_t size() const noexcept { return entries_.size(); }
  void clear() noexcept { entries_.clear(); }

 private:
  std::unordered_map<uint32_t, GlassSurfaceState> entries_;
};

}  // namespace nv::glass_cxx
