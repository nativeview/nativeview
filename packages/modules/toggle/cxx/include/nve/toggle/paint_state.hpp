// Shared per-node snapshot cache and capsule geometry for `nve.toggle` `PaintComponent` adapters
// (GTK4, Qt Widgets/Quick, Windows D2D).
#pragma once

#include "nve_toggle_tables.generated.h"

#include <nve/host/component_registry.hpp>
#include <nve/paint_helpers.hpp>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <unordered_map>

namespace nve::toggle {

struct ToggleEntry {
  bool checked = false;
  bool disabled = false;
  std::string label;
  std::optional<host::Rgba> tint;
  bool defer_to_children = false;

  friend bool operator==(const ToggleEntry&, const ToggleEntry&) = default;
};

struct ToggleGeometry {
  float track_x = 0.0f;
  float track_y = 0.0f;
  float track_w = 0.0f;
  float track_h = 0.0f;
  float radius = 0.0f;
  float thumb_cx = 0.0f;
  float thumb_cy = 0.0f;
  float thumb_r = 0.0f;
  host::Rgba track_color{};
  host::Rgba thumb_color{};
};

/// Computes capsule track + circular thumb geometry matching `nve-toggle-skia`.
[[nodiscard]] inline std::optional<ToggleGeometry> compute_geometry(const ToggleEntry& entry, float w,
                                                                    float h) noexcept {
  if (entry.defer_to_children || !std::isfinite(w) || !std::isfinite(h) || w <= 0.0f || h <= 0.0f) {
    return std::nullopt;
  }
  const float track_h = std::min(h, w / 1.5f);
  const float track_w = std::min(track_h * 1.8f, w);
  if (track_h <= 0.0f || track_w <= 0.0f) return std::nullopt;
  const float ox = (w - track_w) * 0.5f;
  const float oy = (h - track_h) * 0.5f;
  const float radius = track_h * 0.5f;

  host::Rgba track_color{};
  if (entry.checked) {
    const host::Rgba base = entry.tint.value_or(host::rgba_color(0u, 122u, 255u, 255u));
    const uint8_t alpha = entry.disabled ? static_cast<uint8_t>(base.a() / 2u) : base.a();
    track_color = host::rgba_color(base.r(), base.g(), base.b(), alpha);
  } else {
    track_color = host::rgba_color(142u, 142u, 147u, entry.disabled ? 48u : 96u);
  }

  const float inset = std::min(std::clamp(track_h * 0.1f, 1.5f, 3.0f), track_h * 0.4f);
  const float thumb_r = std::max(track_h * 0.5f - inset, 1.0f);
  const float thumb_cx = entry.checked ? (ox + track_w - inset - thumb_r) : (ox + inset + thumb_r);
  const float thumb_cy = oy + track_h * 0.5f;
  const host::Rgba thumb_color = host::rgba_color(255u, 255u, 255u, entry.disabled ? 180u : 255u);

  return ToggleGeometry{ox, oy, track_w, track_h, radius, thumb_cx, thumb_cy, thumb_r, track_color, thumb_color};
}

class TogglePaintState {
 public:
  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     host::PaintInvalidator invalidator, bool full) {
    const auto drop_owner = [&](uint32_t nid) {
      if (entries_.erase(nid) > 0u) invalidator.invalidate(nid);
    };
    host::prune_detached_owners(scene, table, entries_, detached_owners, full, drop_owner);
    for (const uint32_t nid : dirty_owners) {
      const uint32_t idx = host::node_index(nid);
      const auto row = (scene.is_live(idx) && scene.node_id(idx) == nid) ? table.row_of_node(idx) : std::nullopt;
      if (!row) {
        drop_owner(nid);
        continue;
      }
      ToggleEntry next{};
      next.checked = table.boolean(*row, NVE_TABLE_TOGGLE_CHECKED).value_or(false);
      next.disabled = table.boolean(*row, NVE_TABLE_TOGGLE_DISABLED).value_or(false);
      if (const auto span = table.str(*row, NVE_TABLE_TOGGLE_LABEL); span && span->len > 0u) {
        if (const auto sv = scene.text(span->offset, span->len)) next.label.assign(sv->begin(), sv->end());
      }
      next.tint = table.color(*row, NVE_TABLE_TOGGLE_TINT);
      next.defer_to_children = has_visual_children(scene, tables, idx);

      auto [it, inserted] = entries_.try_emplace(nid);
      if (inserted || !(it->second == next)) {
        it->second = std::move(next);
        invalidator.invalidate(nid);
      }
    }
  }

  [[nodiscard]] const ToggleEntry* find(uint32_t node_id) const noexcept {
    const auto it = entries_.find(node_id);
    return it == entries_.end() ? nullptr : &it->second;
  }

  [[nodiscard]] size_t size() const noexcept { return entries_.size(); }
  void clear() noexcept { entries_.clear(); }

 private:
  [[nodiscard]] static bool has_visual_children(const host::SceneReader& scene, const host::SceneTables& tables,
                                                uint32_t node_idx) noexcept {
    const auto kids = scene.node_children(node_idx);
    if (!kids || kids->empty()) return false;
    for (const uint32_t cid : *kids) {
      const uint32_t cidx = host::node_index(cid);
      const host::RowRef ti = tables.text_input.at(cidx);
      if (ti.present() && ti.bits(NVE_TABLE_TEXT_INPUT_INPUT_KIND) == NVE_INPUT_KIND_HIDDEN) continue;
      const host::RowRef lay = tables.layout.at(cidx);
      if (lay.present() && lay.bits(NVE_TABLE_LAYOUT_DISPLAY) == NVE_DISPLAY_NONE) continue;
      return true;
    }
    return false;
  }

  std::unordered_map<uint32_t, ToggleEntry> entries_;
};

}  // namespace nve::toggle
