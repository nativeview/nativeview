// `nve.progress` Windows / Adaptive Cards 1.5 leaf: decodes `nve.progress` rows with
// `nve-progress` fraction-calculation parity (determinate, indeterminate, `counts_down`, overflow-
// safe `i64` timer intervals) and emits weighted `ColumnSet` progress bars with explicit `0..100`
// weights and accessible `Container` styling into any streaming `JsonSink`.
#pragma once

#include <cmath>
#include <concepts>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <string_view>

#include <nve/host/bound_table.hpp>
#include <nve/host/scene_reader.hpp>
#include <nve/progress/nve_progress_tables.generated.h>

namespace nve::progress::windows {

/// Zero-dependency streaming JSON sink concept satisfied by `NveWidgetsWindows`'s `JsonWriter`.
template <class S>
concept JsonSink = requires(S& s, std::string_view sv, int64_t i, double d, bool b) {
  s.begin_object();
  s.end_object();
  s.begin_array();
  s.end_array();
  s.key(sv);
  s.str(sv);
  s.integer(i);
  s.number(d);
  s.boolean(b);
};

/// Decoded `nve.progress` row.
struct ProgressData {
  float value = 0.0f;
  float total = 1.0f;
  bool indeterminate = false;
  bool counts_down = false;
  int64_t timer_start_s = 0;
  int64_t timer_end_s = 0;
  std::optional<host::Rgba> tint;

  [[nodiscard]] constexpr bool has_timer_interval() const noexcept {
    return !indeterminate && timer_end_s > timer_start_s;
  }
};

/// `nve.progress` table reader bound to one `SceneReader`.
class ProgressTable {
 public:
  void bind(const host::SceneReader& scene) noexcept { table_.bind(scene, NVE_TABLE_PROGRESS_DESC); }
  [[nodiscard]] bool has(uint32_t index) const noexcept { return table_.has(index); }

  [[nodiscard]] ProgressData at(uint32_t index) const noexcept {
    const host::RowRef r = table_.at(index);
    return ProgressData{
        r.f32(NVE_TABLE_PROGRESS_VALUE),
        r.f32(NVE_TABLE_PROGRESS_TOTAL),
        r.boolean(NVE_TABLE_PROGRESS_INDETERMINATE),
        r.boolean(NVE_TABLE_PROGRESS_COUNTS_DOWN),
        r.i64(NVE_TABLE_PROGRESS_TIMER_START_S),
        r.i64(NVE_TABLE_PROGRESS_TIMER_END_S),
        r.opt_color(NVE_TABLE_PROGRESS_TINT),
    };
  }

 private:
  host::BoundTable table_;
};

/// Computes the resolved progress fraction in `[0.0f, 1.0f]` at `effective_epoch_s`, or `nullopt`
/// when indeterminate — matching `nve_progress::Progress::compute_fraction` with overflow-safe
/// unsigned `uint64_t` span math (portable across Clang/GCC/MSVC with zero `__int128`).
[[nodiscard]] inline std::optional<float> compute_fraction(const ProgressData& data,
                                                           int64_t effective_epoch_s) noexcept {
  if (data.indeterminate) return std::nullopt;
  float frac = 0.0f;
  if (data.timer_end_s > data.timer_start_s) {
    const uint64_t span = static_cast<uint64_t>(data.timer_end_s) - static_cast<uint64_t>(data.timer_start_s);
    uint64_t elapsed = 0u;
    if (effective_epoch_s >= data.timer_end_s) {
      elapsed = span;
    } else if (effective_epoch_s > data.timer_start_s) {
      elapsed = static_cast<uint64_t>(effective_epoch_s) - static_cast<uint64_t>(data.timer_start_s);
    }
    frac = static_cast<float>(static_cast<double>(elapsed) / static_cast<double>(span));
  } else {
    if (!std::isfinite(data.value) || !std::isfinite(data.total) || data.total <= 0.0f) {
      return 0.0f;
    }
    const double raw = static_cast<double>(data.value) / static_cast<double>(data.total);
    const double clamped = raw < 0.0 ? 0.0 : (raw > 1.0 ? 1.0 : raw);
    frac = static_cast<float>(clamped);
  }
  const float resolved = data.counts_down ? (1.0f - frac) : frac;
  return resolved == 0.0f ? 0.0f : resolved;
}

/// Explicit `0..100` Adaptive Cards column weights resolved from one `ProgressData` row.
struct ProgressWeights {
  int64_t filled = 0;
  int64_t track = 100;
  bool indeterminate = false;
};

[[nodiscard]] inline ProgressWeights resolve_weights(const ProgressData& data,
                                                     int64_t effective_epoch_s) noexcept {
  const std::optional<float> frac = compute_fraction(data, effective_epoch_s);
  if (!frac) {
    return ProgressWeights{40, 60, true};
  }
  const long rounded = std::lround(static_cast<double>(*frac) * 100.0);
  const int64_t filled = rounded < 0L ? 0 : (rounded > 100L ? 100 : static_cast<int64_t>(rounded));
  return ProgressWeights{filled, 100 - filled, false};
}

/// Options controlling AC 1.5 `Progress` bar emission.
struct ProgressEmitOptions {
  /// AC 1.5 `Container.style` for the filled bar segment.
  std::string_view fill_style = "accent";
  /// AC 1.5 `Container.style` for the unfilled track segment.
  std::string_view track_style = "emphasis";
  /// Pixel height token for bar segments (`"6px"`, `"8px"`, etc.).
  std::string_view bar_height = "6px";
  /// Optional accessible caption emitted above the bar as a wrapped `TextBlock`.
  std::string_view accessible_label{};
};

namespace detail {

template <JsonSink Sink>
inline void write_bar_segment_column(Sink& sink, int64_t weight, std::string_view style,
                                     std::string_view bar_height, bool spacing_none) {
  sink.begin_object();
  sink.key("type");
  sink.str("Column");
  if (spacing_none) {
    sink.key("spacing");
    sink.str("none");
  }
  sink.key("width");
  sink.integer(weight);
  sink.key("items");
  sink.begin_array();
  sink.begin_object();
  sink.key("type");
  sink.str("Container");
  sink.key("style");
  sink.str(style);
  sink.key("minHeight");
  sink.str(bar_height);
  sink.key("roundedCorners");
  sink.boolean(true);
  sink.key("items");
  sink.begin_array();
  sink.end_array();
  sink.end_object();
  sink.end_array();
  sink.end_object();
}

}  // namespace detail

/// Emits an Adaptive Cards 1.5 weighted `ColumnSet` progress bar inside an accessible `Container`.
/// Determinate rows emit a single full-width column at `0%` / `100%` (omitting `0`-weight columns
/// so AC 1.5 styled containers never draw padding stubs) or a 2-column `ColumnSet` with
/// `"spacing": "none"` on column 1. Indeterminate rows emit a centered 3-column indicator bar
/// (`30 / 40 / 30`) with `"spacing": "none"` after column 0.
template <JsonSink Sink>
inline void write_adaptive_card_progress(Sink& sink, const ProgressData& data, int64_t effective_epoch_s,
                                         const ProgressEmitOptions& opts = {}) {
  const ProgressWeights w = resolve_weights(data, effective_epoch_s);
  const std::string_view fill_style = opts.fill_style.empty() ? "accent" : opts.fill_style;
  const std::string_view track_style = opts.track_style.empty() ? "emphasis" : opts.track_style;
  const std::string_view bar_height = opts.bar_height.empty() ? "6px" : opts.bar_height;

  sink.begin_object();
  sink.key("type");
  sink.str("Container");
  sink.key("style");
  sink.str("default");
  sink.key("roundedCorners");
  sink.boolean(true);
  sink.key("items");
  sink.begin_array();

  if (!opts.accessible_label.empty()) {
    sink.begin_object();
    sink.key("type");
    sink.str("TextBlock");
    sink.key("text");
    sink.str(opts.accessible_label);
    sink.key("wrap");
    sink.boolean(true);
    sink.key("size");
    sink.str("small");
    sink.key("isSubtle");
    sink.boolean(true);
    sink.end_object();
  }

  sink.begin_object();
  sink.key("type");
  sink.str("ColumnSet");
  sink.key("columns");
  sink.begin_array();

  if (w.indeterminate) {
    detail::write_bar_segment_column(sink, 30, track_style, bar_height, false);
    detail::write_bar_segment_column(sink, 40, fill_style, bar_height, true);
    detail::write_bar_segment_column(sink, 30, track_style, bar_height, true);
  } else if (w.filled == 0) {
    detail::write_bar_segment_column(sink, 100, track_style, bar_height, false);
  } else if (w.track == 0) {
    detail::write_bar_segment_column(sink, 100, fill_style, bar_height, false);
  } else {
    detail::write_bar_segment_column(sink, w.filled, fill_style, bar_height, false);
    detail::write_bar_segment_column(sink, w.track, track_style, bar_height, true);
  }

  sink.end_array();
  sink.end_object();

  sink.end_array();
  sink.end_object();
}

/// Convenience overload decoding `node_index` from a bound `ProgressTable`.
template <JsonSink Sink>
inline void write_adaptive_card_progress(Sink& sink, const ProgressTable& table, uint32_t node_index,
                                         int64_t effective_epoch_s, const ProgressEmitOptions& opts = {}) {
  write_adaptive_card_progress(sink, table.at(node_index), effective_epoch_s, opts);
}

}  // namespace nve::progress::windows
