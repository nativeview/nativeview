// Toolkit-agnostic helpers shared by C++ `PaintComponent` modules: RGBA8888 packing, UTC wall-clock
// epoch seconds, and rounded-rectangle corner-arc tracing.
#pragma once

#include <nv/host/component_registry.hpp>
#include <nv/host/scene_nodes.hpp>
#include <nv/host/scene_reader.hpp>
#include <nv/host/text_style.hpp>

#include <algorithm>
#include <chrono>
#include <cmath>
#include <cstdint>
#include <numbers>
#include <optional>
#include <span>
#include <string>
#include <unordered_map>
#include <vector>

namespace nv::host {

[[nodiscard]] constexpr Rgba rgba_color(uint8_t r, uint8_t g, uint8_t b, uint8_t a = 255u) noexcept {
  return Rgba{static_cast<uint32_t>(r) | (static_cast<uint32_t>(g) << 8u) |
              (static_cast<uint32_t>(b) << 16u) | (static_cast<uint32_t>(a) << 24u)};
}

/// Multiplies `c`'s alpha channel by `factor` clamped to `[0, 1]`.
[[nodiscard]] inline Rgba scale_rgba_alpha(Rgba c, float factor) noexcept {
  const float clamped = std::isfinite(factor) ? std::clamp(factor, 0.0f, 1.0f) : 1.0f;
  const auto a = static_cast<uint8_t>(std::lround(static_cast<float>(c.a()) * clamped));
  return rgba_color(c.r(), c.g(), c.b(), a);
}

/// Shared `Visual` and `Typography` overrides extracted for native control leaves (`checkbox`, `slider`, etc.).
struct ControlStyleOverrides {
  std::optional<Rgba> visual_background;
  std::optional<Rgba> visual_border_color;
  std::optional<float> visual_border_width;
  std::optional<float> visual_border_radius;
  bool has_explicit_opacity = false;

  std::optional<Rgba> text_color;
  std::optional<float> font_size;
  std::optional<uint16_t> font_weight;
  std::string font_family;

  [[nodiscard]] constexpr bool has_visual_border() const noexcept {
    return visual_border_width.has_value() && *visual_border_width > 0.0f && visual_border_color.has_value() &&
           visual_border_color->a() > 0u;
  }

  /// Alpha dim factor for layered hosts that already apply `Visual.opacity` at the widget/layer level.
  [[nodiscard]] constexpr float disabled_alpha_scale(bool disabled) const noexcept {
    return (disabled && !has_explicit_opacity) ? 0.5f : 1.0f;
  }

  friend bool operator==(const ControlStyleOverrides&, const ControlStyleOverrides&) = default;
};

/// Reads explicit `Visual` and `Typography` overrides (plus inherited font family) for `node_index`.
inline void read_control_style_overrides(const SceneReader& scene, const SceneTables& tables, uint32_t node_index,
                                         ControlStyleOverrides& out) {
  out = ControlStyleOverrides{};
  if (const NvNodeRow* node_row = scene.row(node_index)) {
    if (const RowRef vr = tables.visual.at(node_index, *node_row); vr.present()) {
      const Rgba bg{vr.bits(NV_TABLE_VISUAL_BACKGROUND)};
      if (bg.a() > 0u) out.visual_background = bg;

      const Rgba bc{vr.bits(NV_TABLE_VISUAL_BORDER_COLOR)};
      if (bc.a() > 0u) out.visual_border_color = bc;

      const float bw = vr.f32(NV_TABLE_VISUAL_BORDER_WIDTH);
      if (std::isfinite(bw) && bw > 0.0f) out.visual_border_width = bw;

      const float br = vr.f32(NV_TABLE_VISUAL_BORDER_RADIUS);
      if (std::isfinite(br) && br > 0.0f) out.visual_border_radius = br;

      const float op = vr.f32(NV_TABLE_VISUAL_OPACITY);
      if (std::isfinite(op) && op >= 0.0f && op < 1.0f) out.has_explicit_opacity = true;
    }

    if (const RowRef tr = tables.typography.at(node_index, *node_row); tr.present()) {
      if (tr.is_explicit(NV_TABLE_TYPOGRAPHY_COLOR)) {
        out.text_color = Rgba{tr.bits(NV_TABLE_TYPOGRAPHY_COLOR)};
      }
      if (tr.is_explicit(NV_TABLE_TYPOGRAPHY_FONT_SIZE)) {
        const float sz = tr.f32(NV_TABLE_TYPOGRAPHY_FONT_SIZE);
        if (std::isfinite(sz) && sz > 0.0f) out.font_size = sz;
      }
      if (tr.is_explicit(NV_TABLE_TYPOGRAPHY_FONT_WEIGHT)) {
        const uint32_t fw = tr.bits(NV_TABLE_TYPOGRAPHY_FONT_WEIGHT);
        if (fw > 0u) out.font_weight = static_cast<uint16_t>(fw);
      }
    }
  }
  out.font_family.assign(resolve_inherited_text_style(scene, tables.typography, node_index).font_family);
}

[[nodiscard]] inline int64_t current_epoch_seconds() noexcept {
  const auto now = std::chrono::system_clock::now().time_since_epoch();
  return static_cast<int64_t>(std::chrono::duration_cast<std::chrono::seconds>(now).count());
}

/// Emits the 4 clockwise corner arcs `(cx, cy, radius, start_rad, end_rad)` of a rounded rectangle.
template <class ArcFn>
inline void trace_rounded_rect(double x, double y, double w, double h, double r, ArcFn&& arc) noexcept {
  constexpr double kPi = std::numbers::pi;
  const double rr = std::clamp(r, 0.0, 0.5 * std::min(w, h));
  arc(x + w - rr, y + rr, rr, -0.5 * kPi, 0.0);
  arc(x + w - rr, y + h - rr, rr, 0.0, 0.5 * kPi);
  arc(x + rr, y + h - rr, rr, 0.5 * kPi, kPi);
  arc(x + rr, y + rr, rr, kPi, 1.5 * kPi);
}

/// True when `node_idx` has at least one live, non-inline, non-`display: none`, non-hoisted child
/// (matches Rust `nativeview_tables::tables::has_visual_children`).
[[nodiscard]] inline bool has_visual_children(const SceneReader& scene, uint32_t node_idx) noexcept {
  const auto kids = scene.node_children(node_idx);
  if (!kids || kids->empty()) return false;
  for (const uint32_t cid : *kids) {
    const uint32_t cidx = node_index(cid);
    if (!scene.is_live(cidx) || scene.node_id(cidx) != cid) continue;
    if (scene.is_inline(cidx) || scene.box_kind(cidx) == NV_BOX_KIND_NONE) continue;
    if (scene.top_layer_state(cid) == NV_TOP_LAYER_STATE_HOISTED) continue;
    return true;
  }
  return false;
}

/// True when `nid` still refers to a live node owning a row in `table`.
[[nodiscard]] inline bool is_live_table_owner(const SceneReader& scene, const TableReader& table,
                                              uint32_t nid) noexcept {
  const uint32_t idx = node_index(nid);
  return scene.is_live(idx) && scene.node_id(idx) == nid && table.row_of_node(idx).has_value();
}

/// Drops `detached_owners` and, on non-incremental (`full == true`) syncs, prunes cached entries
/// whose owner is no longer live in `table`.
template <class Map, class DropFn>
inline void prune_detached_owners(const SceneReader& scene, const TableReader& table, const Map& entries,
                                  std::span<const uint32_t> detached_owners, bool full, DropFn&& drop_owner) {
  for (const uint32_t nid : detached_owners) drop_owner(nid);
  if (!full || entries.empty()) return;
  std::vector<uint32_t> stale;
  for (const auto& [nid, _] : entries) {
    if (!is_live_table_owner(scene, table, nid)) stale.push_back(nid);
  }
  for (const uint32_t nid : stale) drop_owner(nid);
}

/// Generic per-node paint-entry cache backed by a `resolve_fn(scene, tables, table, idx, resolved)`
/// returning `bool`, where `resolved.to_paint_entry()` yields `Entry`.
template <class Resolved, class Entry, auto ResolveFn>
class ResolvedPaintState {
 public:
  void prepare_batch(const SceneReader& scene, const SceneTables& tables, const TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     PaintInvalidator invalidator, bool full) {
    const auto drop_owner = [&](uint32_t nid) {
      if (entries_.erase(nid) > 0u) invalidator.invalidate(nid);
    };
    prune_detached_owners(scene, table, entries_, detached_owners, full, drop_owner);
    Resolved resolved;
    for (const uint32_t nid : dirty_owners) {
      const uint32_t idx = node_index(nid);
      if (!scene.is_live(idx) || scene.node_id(idx) != nid || !ResolveFn(scene, tables, table, idx, resolved)) {
        drop_owner(nid);
        continue;
      }
      const Entry next = resolved.to_paint_entry();
      auto [it, inserted] = entries_.try_emplace(nid);
      if (inserted || !(it->second == next)) {
        it->second = next;
        invalidator.invalidate(nid);
      }
    }
  }

  [[nodiscard]] const Entry* find(uint32_t node_id) const noexcept {
    const auto it = entries_.find(node_id);
    return it == entries_.end() ? nullptr : &it->second;
  }

  [[nodiscard]] size_t size() const noexcept { return entries_.size(); }
  void clear() noexcept { entries_.clear(); }

 private:
  std::unordered_map<uint32_t, Entry> entries_;
};

}  // namespace nv::host
