// Shared per-node snapshot cache, fraction evaluator, and geometry for `nv.progress`
// `PaintComponent` adapters (GTK4, Qt Widgets/Quick, Windows D2D) and Adaptive Cards leaves.
#pragma once

#include "nv_progress_policy.generated.h"
#include "nv_progress_tables.generated.h"

#include <nv/host/component_registry.hpp>
#include <nv/host/text_style.hpp>
#include <nv/paint_helpers.hpp>

#include <bit>
#include <cmath>
#include <cstdint>
#include <optional>
#include <span>
#include <unordered_map>
#include <unordered_set>

namespace nv::progress {

/// Single-source default standalone linear progress dimensions in logical px.
inline constexpr float kDefaultWidthPx = static_cast<float>(NV_PROGRESS_DEFAULT_WIDTH_PX);
inline constexpr float kDefaultHeightPx = static_cast<float>(NV_PROGRESS_DEFAULT_HEIGHT_PX);

struct ProgressEntry {
  float value = 0.0f;
  float total = 1.0f;
  bool indeterminate = false;
  bool counts_down = false;
  int64_t timer_start_s = 0;
  int64_t timer_end_s = 0;
  std::optional<host::Rgba> tint;
  host::Rgba fallback_color{0xFF000000u};

  [[nodiscard]] constexpr bool has_timer_interval() const noexcept {
    return !indeterminate && timer_end_s > timer_start_s;
  }

  [[nodiscard]] constexpr bool is_timer_active_at(int64_t now_s) const noexcept {
    return has_timer_interval() && now_s < timer_end_s;
  }

  [[nodiscard]] bool operator==(const ProgressEntry& o) const noexcept {
    return std::bit_cast<uint32_t>(value) == std::bit_cast<uint32_t>(o.value) &&
           std::bit_cast<uint32_t>(total) == std::bit_cast<uint32_t>(o.total) &&
           indeterminate == o.indeterminate && counts_down == o.counts_down && timer_start_s == o.timer_start_s &&
           timer_end_s == o.timer_end_s && tint == o.tint && fallback_color == o.fallback_color;
  }
};

/// Computes the resolved progress fraction in `[0.0f, 1.0f]` at `effective_epoch_s`, or `nullopt`
/// when indeterminate — matching `nativeview_progress::Progress::compute_fraction` with overflow-safe
/// unsigned `uint64_t` span math (portable across Clang/GCC/MSVC with zero `__int128`).
[[nodiscard]] inline std::optional<float> compute_fraction(float value, float total, bool indeterminate,
                                                           bool counts_down, int64_t timer_start_s,
                                                           int64_t timer_end_s, int64_t effective_epoch_s) noexcept {
  if (indeterminate) return std::nullopt;
  float frac = 0.0f;
  if (timer_end_s > timer_start_s) {
    const uint64_t span = static_cast<uint64_t>(timer_end_s) - static_cast<uint64_t>(timer_start_s);
    uint64_t elapsed = 0u;
    if (effective_epoch_s >= timer_end_s) {
      elapsed = span;
    } else if (effective_epoch_s > timer_start_s) {
      elapsed = static_cast<uint64_t>(effective_epoch_s) - static_cast<uint64_t>(timer_start_s);
    }
    frac = static_cast<float>(static_cast<double>(elapsed) / static_cast<double>(span));
  } else {
    if (!std::isfinite(value) || !std::isfinite(total) || total <= 0.0f) return 0.0f;
    const double raw = static_cast<double>(value) / static_cast<double>(total);
    const double clamped = raw < 0.0 ? 0.0 : (raw > 1.0 ? 1.0 : raw);
    frac = static_cast<float>(clamped);
  }
  const float resolved = counts_down ? (1.0f - frac) : frac;
  return resolved == 0.0f ? 0.0f : resolved;
}

[[nodiscard]] inline std::optional<float> compute_fraction(const ProgressEntry& entry,
                                                           int64_t effective_epoch_s) noexcept {
  return compute_fraction(entry.value, entry.total, entry.indeterminate, entry.counts_down, entry.timer_start_s,
                          entry.timer_end_s, effective_epoch_s);
}

using host::current_epoch_seconds;

struct ProgressBarGeometry {
  float bar_y = 0.0f;
  float bar_h = 0.0f;
  float radius = 0.0f;
  bool has_segment = false;
  float seg_x = 0.0f;
  float seg_w = 0.0f;
  host::Rgba fg{};
  host::Rgba track{};
};

/// Computes rounded track + filled segment (or centered indeterminate capsule) matching `nativeview-progress-skia`.
[[nodiscard]] inline std::optional<ProgressBarGeometry> compute_geometry(const ProgressEntry& entry, float w, float h,
                                                                         int64_t now_s) noexcept {
  if (!std::isfinite(w) || !std::isfinite(h) || w <= 0.0f || h <= 0.0f) return std::nullopt;
  ProgressBarGeometry out{};
  out.fg = entry.tint.value_or(entry.fallback_color);
  const uint32_t raw_bg_a = (static_cast<uint32_t>(out.fg.a()) * 51u + 127u) / 255u;
  const uint8_t bg_a = static_cast<uint8_t>(raw_bg_a < 24u ? 24u : raw_bg_a);
  out.track = host::rgba_color(out.fg.r(), out.fg.g(), out.fg.b(), bg_a);
  out.bar_h = h <= 12.0f ? h : 8.0f;
  out.bar_y = (h - out.bar_h) * 0.5f;
  out.radius = out.bar_h * 0.5f;

  const std::optional<float> frac = compute_fraction(entry, now_s);
  if (!frac) {
    out.has_segment = true;
    out.seg_x = w * 0.325f;
    out.seg_w = w * 0.35f;
  } else if (*frac > 0.0f) {
    out.has_segment = true;
    out.seg_x = 0.0f;
    out.seg_w = w * (*frac);
  }
  return out;
}

class ProgressPaintState {
 public:
  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     host::PaintInvalidator invalidator, bool full) {
    const auto drop_owner = [&](uint32_t nid) {
      live_nodes_.erase(nid);
      deferred_nodes_.erase(nid);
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
      ProgressEntry next{};
      next.value = table.f32(*row, NV_TABLE_PROGRESS_VALUE).value_or(0.0f);
      next.total = table.f32(*row, NV_TABLE_PROGRESS_TOTAL).value_or(1.0f);
      next.indeterminate = table.boolean(*row, NV_TABLE_PROGRESS_INDETERMINATE).value_or(false);
      next.counts_down = table.boolean(*row, NV_TABLE_PROGRESS_COUNTS_DOWN).value_or(false);
      next.timer_start_s = table.i64(*row, NV_TABLE_PROGRESS_TIMER_START_S).value_or(0);
      next.timer_end_s = table.i64(*row, NV_TABLE_PROGRESS_TIMER_END_S).value_or(0);
      next.tint = table.color(*row, NV_TABLE_PROGRESS_TINT);
      next.fallback_color = host::Rgba{host::resolve_inherited_text_color(scene, tables.typography, idx)};

      if (next.has_timer_interval()) live_nodes_.insert(nid);
      else live_nodes_.erase(nid);

      const bool defer = host::has_visual_children(scene, idx);
      const bool was_deferred = deferred_nodes_.contains(nid);
      if (defer) deferred_nodes_.insert(nid);
      else deferred_nodes_.erase(nid);

      auto [it, inserted] = entries_.try_emplace(nid);
      if (inserted || !(it->second == next) || defer != was_deferred) {
        it->second = next;
        invalidator.invalidate(nid);
      }
    }
  }

  [[nodiscard]] const ProgressEntry* find(uint32_t node_id) const noexcept {
    const auto it = entries_.find(node_id);
    return it == entries_.end() ? nullptr : &it->second;
  }

  [[nodiscard]] bool is_deferred(uint32_t node_id) const noexcept { return deferred_nodes_.contains(node_id); }
  [[nodiscard]] bool has_live_nodes() const noexcept { return !live_nodes_.empty(); }
  void invalidate_live_nodes(host::PaintInvalidator invalidator) const noexcept {
    for (const uint32_t nid : live_nodes_) invalidator.invalidate(nid);
  }
  [[nodiscard]] size_t size() const noexcept { return entries_.size(); }
  void clear() noexcept {
    entries_.clear();
    live_nodes_.clear();
    deferred_nodes_.clear();
  }

 private:
  std::unordered_map<uint32_t, ProgressEntry> entries_;
  std::unordered_set<uint32_t> live_nodes_;
  std::unordered_set<uint32_t> deferred_nodes_;
};

}  // namespace nv::progress
