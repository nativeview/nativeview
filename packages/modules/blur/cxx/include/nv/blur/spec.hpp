// Single-source C++20 `nv.blur_surface` spec decoder, clamping/sanitization matching Rust
// `nativeview-blur`, and shared per-node state for desktop leaves (GTK4, Qt 6, Windows).
#pragma once

#include <nv/blur/nv_blur_tables.generated.h>
#include <nv/generated/nv_tables.generated.h>
#include <nv/host/component_registry.hpp>
#include <nv/host/scene_reader.hpp>
#include <nv/host/table_reader.hpp>
#include <nv/paint_helpers.hpp>

#include <algorithm>
#include <bit>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <span>
#include <unordered_map>

namespace nv::blur_cxx {

/// Platform-native backdrop blur material style (wire discriminants locked to generated
/// `NV_BLUR_MATERIAL_*` constants from `packages/modules/blur/src/lib.rs`).
enum class BlurMaterial : uint8_t {
  UltraThin = NV_BLUR_MATERIAL_ULTRA_THIN,
  Thin = NV_BLUR_MATERIAL_THIN,
  Regular = NV_BLUR_MATERIAL_REGULAR,
  Thick = NV_BLUR_MATERIAL_THICK,
  Chrome = NV_BLUR_MATERIAL_CHROME,
  SystemMaterial = NV_BLUR_MATERIAL_SYSTEM_MATERIAL,
};

static_assert(static_cast<uint32_t>(BlurMaterial::UltraThin) == NV_BLUR_MATERIAL_ULTRA_THIN);
static_assert(static_cast<uint32_t>(BlurMaterial::Thin) == NV_BLUR_MATERIAL_THIN);
static_assert(static_cast<uint32_t>(BlurMaterial::Regular) == NV_BLUR_MATERIAL_REGULAR);
static_assert(static_cast<uint32_t>(BlurMaterial::Thick) == NV_BLUR_MATERIAL_THICK);
static_assert(static_cast<uint32_t>(BlurMaterial::Chrome) == NV_BLUR_MATERIAL_CHROME);
static_assert(static_cast<uint32_t>(BlurMaterial::SystemMaterial) == NV_BLUR_MATERIAL_SYSTEM_MATERIAL);

/// Decodes a wire `BlurMaterial` discriminant, defaulting out-of-range values to `Regular`.
[[nodiscard]] constexpr BlurMaterial decode_material(uint32_t raw) noexcept {
  switch (raw) {
    case NV_BLUR_MATERIAL_ULTRA_THIN:
      return BlurMaterial::UltraThin;
    case NV_BLUR_MATERIAL_THIN:
      return BlurMaterial::Thin;
    case NV_BLUR_MATERIAL_REGULAR:
      return BlurMaterial::Regular;
    case NV_BLUR_MATERIAL_THICK:
      return BlurMaterial::Thick;
    case NV_BLUR_MATERIAL_CHROME:
      return BlurMaterial::Chrome;
    case NV_BLUR_MATERIAL_SYSTEM_MATERIAL:
      return BlurMaterial::SystemMaterial;
    default:
      return BlurMaterial::Regular;
  }
}

/// Base logical blur radius / Gaussian sigma in px matching `nativeview_blur::BlurMaterial::css_blur_px()`.
[[nodiscard]] constexpr float base_blur_radius_px(BlurMaterial material) noexcept {
  switch (material) {
    case BlurMaterial::UltraThin:
      return 6.0f;
    case BlurMaterial::Thin:
      return 10.0f;
    case BlurMaterial::Regular:
      return 16.0f;
    case BlurMaterial::Thick:
      return 24.0f;
    case BlurMaterial::Chrome:
      return 20.0f;
    case BlurMaterial::SystemMaterial:
      return 18.0f;
  }
  return 16.0f;
}

/// Clamps `intensity` into `[0.0, 1.0]`, defaulting non-finite values to `1.0`
/// (matches `nativeview_blur::sanitize_blur_intensity`).
[[nodiscard]] inline float sanitize_intensity(float intensity) noexcept {
  return std::isfinite(intensity) ? std::clamp(intensity, 0.0f, 1.0f) : 1.0f;
}

/// Resolves the effective logical blur radius in px for `material` and `intensity`
/// (matches `nativeview_blur::BlurMaterial::blur_radius_px`).
[[nodiscard]] inline float resolve_blur_radius_px(BlurMaterial material, float intensity) noexcept {
  return std::max(0.0f, base_blur_radius_px(material) * sanitize_intensity(intensity));
}

/// Sanitizes opacity into `[0.0, 1.0]`, defaulting non-finite values to `1.0`.
[[nodiscard]] inline float sanitize_opacity(float opacity) noexcept {
  return std::isfinite(opacity) ? std::clamp(opacity, 0.0f, 1.0f) : 1.0f;
}

/// Clamps a logical corner radius into `[0.0, 0.5 * min(width, height)]`.
[[nodiscard]] inline float clamp_corner_radius(float radius, float width, float height) noexcept {
  if (!std::isfinite(radius) || radius <= 0.0f || !std::isfinite(width) || !std::isfinite(height) ||
      width <= 0.0f || height <= 0.0f) {
    return 0.0f;
  }
  return std::min(radius, 0.5f * std::min(width, height));
}

/// Packs RGBA8888 channels into `host::Rgba`.
[[nodiscard]] constexpr host::Rgba pack_rgba(uint8_t r, uint8_t g, uint8_t b, uint8_t a) noexcept {
  return host::Rgba{static_cast<uint32_t>(r) | (static_cast<uint32_t>(g) << 8u) |
                    (static_cast<uint32_t>(b) << 16u) | (static_cast<uint32_t>(a) << 24u)};
}

/// Translucent neutral material frost tint used for blurred backdrop plates / fallback tinting
/// when a surface renders a material blur without an explicit opaque backdrop.
[[nodiscard]] inline host::Rgba material_frost_tint(BlurMaterial material, float intensity) noexcept {
  const float k = sanitize_intensity(intensity);
  if (k <= 0.0f) return host::Rgba{0u};
  float base_alpha = 0.22f;
  switch (material) {
    case BlurMaterial::UltraThin:
      base_alpha = 0.12f;
      break;
    case BlurMaterial::Thin:
      base_alpha = 0.16f;
      break;
    case BlurMaterial::Regular:
      base_alpha = 0.22f;
      break;
    case BlurMaterial::Thick:
      base_alpha = 0.30f;
      break;
    case BlurMaterial::Chrome:
      base_alpha = 0.26f;
      break;
    case BlurMaterial::SystemMaterial:
      base_alpha = 0.24f;
      break;
  }
  const auto a = static_cast<uint8_t>(std::clamp(std::lround(base_alpha * k * 255.0f), 0L, 255L));
  return pack_rgba(255u, 255u, 255u, a);
}

/// Scales the alpha channel of `color` by `factor` in `[0.0, 1.0]`.
[[nodiscard]] inline host::Rgba scale_alpha(host::Rgba color, float factor) noexcept {
  const float f = std::isfinite(factor) ? std::clamp(factor, 0.0f, 1.0f) : 1.0f;
  const auto a = static_cast<uint8_t>(std::clamp(std::lround(static_cast<float>(color.a()) * f), 0L, 255L));
  return pack_rgba(color.r(), color.g(), color.b(), a);
}

/// Decoded `nv.blur_surface` row.
struct BlurRow {
  BlurMaterial material = BlurMaterial::Regular;
  float intensity = 1.0f;
  std::optional<host::Rgba> tint;

  [[nodiscard]] float blur_radius_px() const noexcept {
    return resolve_blur_radius_px(material, intensity);
  }

  /// Returns `tint` only when present with non-zero alpha (zero-alpha tint is treated as absent,
  /// matching `nativeview-blur-skia`, `nativeview-blur-web`, and `nativeview_blur_flutter`).
  [[nodiscard]] std::optional<host::Rgba> effective_tint() const noexcept {
    if (tint.has_value() && tint->a() > 0u) return tint;
    return std::nullopt;
  }

  [[nodiscard]] bool operator==(const BlurRow& o) const noexcept {
    const bool same_tint =
        tint.has_value() == o.tint.has_value() && (!tint.has_value() || tint->packed == o.tint->packed);
    return material == o.material && std::bit_cast<uint32_t>(intensity) == std::bit_cast<uint32_t>(o.intensity) &&
           same_tint;
  }

  [[nodiscard]] static std::optional<BlurRow> from_table(const host::TableReader& table, uint32_t row_index) noexcept {
    if (row_index >= table.row_count()) return std::nullopt;
    BlurRow out;
    out.material = decode_material(table.enum_value(row_index, NV_TABLE_BLUR_SURFACE_MATERIAL)
                                       .value_or(NV_BLUR_MATERIAL_REGULAR));
    out.intensity = sanitize_intensity(table.f32(row_index, NV_TABLE_BLUR_SURFACE_INTENSITY).value_or(1.0f));
    out.tint = table.color(row_index, NV_TABLE_BLUR_SURFACE_TINT);
    return out;
  }
};

/// Resolved per-node snapshot combining `nv.blur_surface` and `nv.visual` corner/opacity properties.
struct BlurSurfaceState {
  BlurRow row{};
  float border_radius = 0.0f;
  uint8_t corner_curve = NV_CORNER_CURVE_CIRCULAR;
  float opacity = 1.0f;
  bool visible = true;

  [[nodiscard]] float blur_radius_px() const noexcept { return row.blur_radius_px(); }

  [[nodiscard]] std::optional<host::Rgba> effective_tint() const noexcept { return row.effective_tint(); }

  [[nodiscard]] float clamped_radius(float width, float height) const noexcept {
    return clamp_corner_radius(border_radius, width, height);
  }

  [[nodiscard]] bool is_continuous_corners() const noexcept {
    return corner_curve == NV_CORNER_CURVE_CONTINUOUS;
  }

  [[nodiscard]] bool has_effect() const noexcept {
    return visible && opacity > 0.001f && (blur_radius_px() > 0.0f || effective_tint().has_value());
  }

  [[nodiscard]] bool operator==(const BlurSurfaceState& o) const noexcept {
    return row == o.row &&
           std::bit_cast<uint32_t>(border_radius) == std::bit_cast<uint32_t>(o.border_radius) &&
           corner_curve == o.corner_curve &&
           std::bit_cast<uint32_t>(opacity) == std::bit_cast<uint32_t>(o.opacity) &&
           visible == o.visible;
  }

  [[nodiscard]] static std::optional<BlurSurfaceState> read_node(const host::SceneReader& scene,
                                                                 const host::SceneTables& tables,
                                                                 const host::TableReader& blur_table,
                                                                 uint32_t node_index,
                                                                 uint32_t row_index) noexcept {
    const auto decoded = BlurRow::from_table(blur_table, row_index);
    if (!decoded) return std::nullopt;
    BlurSurfaceState out;
    out.row = *decoded;
    if (const NvNodeRow* node_row = scene.row(node_index)) {
      if (const host::RowRef vr = tables.visual.at(node_index, *node_row); vr.present()) {
        const float br = vr.f32(NV_TABLE_VISUAL_BORDER_RADIUS);
        out.border_radius = (std::isfinite(br) && br > 0.0f) ? br : 0.0f;
        out.corner_curve = static_cast<uint8_t>(vr.bits(NV_TABLE_VISUAL_CORNER_CURVE));
        out.opacity = sanitize_opacity(vr.f32(NV_TABLE_VISUAL_OPACITY));
        out.visible = vr.bits(NV_TABLE_VISUAL_VISIBILITY) != NV_VISIBILITY_HIDDEN;
      }
    }
    return out;
  }
};

/// Shared per-node state table for `nv.blur_surface` desktop `PaintComponent` adapters.
class BlurPaintState {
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
      if (!row_idx) {
        drop_owner(nid);
        return;
      }
      const auto next = BlurSurfaceState::read_node(scene, tables, table, idx, *row_idx);
      if (!next) {
        drop_owner(nid);
        return;
      }
      auto [it, inserted] = entries_.try_emplace(nid, *next);
      if (inserted) {
        invalidator.invalidate(nid);
      } else if (!(it->second == *next)) {
        it->second = *next;
        invalidator.invalidate(nid);
      }
    };

    host::for_each_unique_owner(dirty_owners, resource_dirty_owners, full, sync_owner);
  }

  [[nodiscard]] const BlurSurfaceState* find(uint32_t node_id) const noexcept {
    const auto it = entries_.find(node_id);
    return it == entries_.end() ? nullptr : &it->second;
  }

  [[nodiscard]] size_t size() const noexcept { return entries_.size(); }
  void clear() noexcept { entries_.clear(); }

 private:
  std::unordered_map<uint32_t, BlurSurfaceState> entries_;
};

}  // namespace nv::blur_cxx
