// Shared C++20 `nv.progress` state decoder and style override reader for desktop native leaves
// (GTK4 `GtkProgressBar`, Qt Widgets `QProgressBar` / Quick `QQuickPaintedItem`, Windows
// `PROGRESS_CLASSW` / D2D).
#pragma once

#include <nv/progress/paint_state.hpp>

#include <nv/host/leaf_measure.hpp>
#include <nv/host/scene_nodes.hpp>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <optional>

namespace nv::progress {

/// Intrinsic `nv/host/leaf_measure.hpp` helper matching Rust `ProgressMeasureHook`.
[[nodiscard]] inline bool measure_progress_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h,
                                                float default_w = kDefaultWidthPx,
                                                float default_h = kDefaultHeightPx) noexcept {
  return host::leaf_measure_clamped_box(input, default_w, default_h, 0.0f, out_w, out_h);
}

/// Fully resolved state and style overrides for one `nv.progress` node.
struct ProgressResolvedState {
  ProgressEntry entry{};
  bool has_visual_children = false;

  std::optional<host::Rgba> visual_background;
  std::optional<host::Rgba> visual_border_color;
  std::optional<float> visual_border_width;
  std::optional<float> visual_border_radius;

  [[nodiscard]] constexpr bool defer_to_children() const noexcept { return has_visual_children; }
  [[nodiscard]] constexpr bool indeterminate() const noexcept { return entry.indeterminate; }
  [[nodiscard]] constexpr bool has_timer_interval() const noexcept { return entry.has_timer_interval(); }
  [[nodiscard]] constexpr bool is_timer_active_at(int64_t now_s) const noexcept {
    return entry.is_timer_active_at(now_s);
  }
  [[nodiscard]] constexpr bool has_visual_border() const noexcept {
    return visual_border_width.has_value() && *visual_border_width > 0.0f && visual_border_color.has_value() &&
           visual_border_color->a() > 0u;
  }

  [[nodiscard]] constexpr host::Rgba active_color() const noexcept {
    return entry.tint.value_or(entry.fallback_color);
  }

  [[nodiscard]] std::optional<float> fraction_at(int64_t epoch_s) const noexcept {
    return compute_fraction(entry, epoch_s);
  }

  /// Quantizes a determinate fraction in `[0, 1]` to a `[0, 1000]` step for integer progress bars.
  [[nodiscard]] int step_1000_at(int64_t epoch_s) const noexcept {
    const std::optional<float> frac = fraction_at(epoch_s);
    if (!frac) return 0;
    const long step = std::lround(static_cast<double>(*frac) * 1000.0);
    return static_cast<int>(std::clamp<long>(step, 0L, 1000L));
  }

  friend bool operator==(const ProgressResolvedState&, const ProgressResolvedState&) = default;
};

/// Resolves one `nv.progress` node's fields, inherited fallback color, `Visual` overrides, and
/// `has_visual_children` deferral flag into `out`.
[[nodiscard]] inline bool resolve_progress_state(const host::SceneReader& scene, const host::SceneTables& tables,
                                                 const host::TableReader& progress_table, uint32_t node_index,
                                                 ProgressResolvedState& out) noexcept {
  const std::optional<uint32_t> row_idx = progress_table.row_of_node(node_index);
  if (!row_idx) return false;

  out = ProgressResolvedState{};
  out.entry.value = progress_table.f32(*row_idx, NV_TABLE_PROGRESS_VALUE).value_or(0.0f);
  out.entry.total = progress_table.f32(*row_idx, NV_TABLE_PROGRESS_TOTAL).value_or(1.0f);
  out.entry.indeterminate = progress_table.boolean(*row_idx, NV_TABLE_PROGRESS_INDETERMINATE).value_or(false);
  out.entry.counts_down = progress_table.boolean(*row_idx, NV_TABLE_PROGRESS_COUNTS_DOWN).value_or(false);
  out.entry.timer_start_s = progress_table.i64(*row_idx, NV_TABLE_PROGRESS_TIMER_START_S).value_or(0);
  out.entry.timer_end_s = progress_table.i64(*row_idx, NV_TABLE_PROGRESS_TIMER_END_S).value_or(0);
  out.entry.tint = progress_table.color(*row_idx, NV_TABLE_PROGRESS_TINT);
  out.entry.fallback_color = host::Rgba{host::resolve_inherited_text_color(scene, tables.typography, node_index)};
  out.has_visual_children = host::has_visual_children(scene, node_index);

  if (const NvNodeRow* node_row = scene.row(node_index)) {
    if (const host::RowRef vr = tables.visual.at(node_index, *node_row); vr.present()) {
      const host::Rgba bg{vr.bits(NV_TABLE_VISUAL_BACKGROUND)};
      if (bg.a() > 0u) out.visual_background = bg;

      const host::Rgba bc{vr.bits(NV_TABLE_VISUAL_BORDER_COLOR)};
      if (bc.a() > 0u) out.visual_border_color = bc;

      const float bw = vr.f32(NV_TABLE_VISUAL_BORDER_WIDTH);
      if (std::isfinite(bw) && bw > 0.0f) out.visual_border_width = bw;

      const float br = vr.f32(NV_TABLE_VISUAL_BORDER_RADIUS);
      if (std::isfinite(br) && br > 0.0f) out.visual_border_radius = br;
    }
  }
  return true;
}

/// Computes `NativeViewComponent::subtag` for a node carrying `nv.progress`:
///   bit 0 = `has_visual_children` (`0` = native progress bar, `1` = child-deferral container).
[[nodiscard]] inline uint16_t progress_subtag(const host::SceneReader& scene, uint32_t node_index) noexcept {
  return host::has_visual_children(scene, node_index) ? 1u : 0u;
}

}  // namespace nv::progress
