// Toolkit-agnostic helpers shared by C++ `PaintComponent` modules: RGBA8888 packing, UTC wall-clock
// epoch seconds, and rounded-rectangle corner-arc tracing.
#pragma once

#include <nv/host/scene_reader.hpp>

#include <algorithm>
#include <chrono>
#include <cstdint>
#include <numbers>
#include <span>
#include <vector>

namespace nv::host {

[[nodiscard]] constexpr Rgba rgba_color(uint8_t r, uint8_t g, uint8_t b, uint8_t a = 255u) noexcept {
  return Rgba{static_cast<uint32_t>(r) | (static_cast<uint32_t>(g) << 8u) |
              (static_cast<uint32_t>(b) << 16u) | (static_cast<uint32_t>(a) << 24u)};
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

}  // namespace nv::host
