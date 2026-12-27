// `nv.date_text` Windows / Adaptive Cards 1.5 leaf: decodes `nv.date_text` rows, formats
// deterministic static text at `effective_epoch_s` matching `nativeview-date-text` (overflow-safe across
// the full `int64_t` range with zero signed-overflow UB and zero `__int128`), and emits AC 1.5
// `TextBlock` fragments (`wrap: true`) with typography size/weight bucket mapping.
#pragma once

#include <charconv>
#include <cmath>
#include <concepts>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <string>
#include <string_view>

#include <nv/date_text/paint_state.hpp>
#include <nv/host/bound_table.hpp>
#include <nv/host/scene_reader.hpp>

namespace nv::date_text::windows {

/// Zero-dependency streaming JSON sink concept satisfied by `NvWidgetsWindows`'s `JsonWriter`.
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

using nv::date_text::DateTextMode;
using nv::date_text::RelativeTimestampStyle;
using nv::date_text::UtcComponents;
using nv::date_text::utc_components;

/// Decoded `nv.date_text` row.
struct DateTextData {
  int64_t start_epoch_s = 0;
  int64_t target_epoch_s = 0;
  DateTextMode mode = DateTextMode::Timer;
  std::string_view fallback{};
  RelativeTimestampStyle relative_style = RelativeTimestampStyle::Compact;
  std::string_view time_zone{};
  std::string_view locale{};
};

/// `nv.date_text` table reader bound to one `SceneReader`.
class DateTextTable {
 public:
  void bind(const host::SceneReader& scene) noexcept { table_.bind(scene, NV_TABLE_DATE_TEXT_DESC); }
  [[nodiscard]] bool has(uint32_t index) const noexcept { return table_.has(index); }

  [[nodiscard]] DateTextData at(const host::SceneReader& scene, uint32_t index) const noexcept {
    const host::RowRef r = table_.at(index);
    const uint32_t raw_mode = r.bits(NV_TABLE_DATE_TEXT_MODE);
    const DateTextMode mode = raw_mode <= NV_DATE_TEXT_MODE_OFFSET
                                  ? static_cast<DateTextMode>(raw_mode)
                                  : DateTextMode::Timer;
    const uint32_t raw_rel = r.bits(NV_TABLE_DATE_TEXT_RELATIVE_STYLE);
    const RelativeTimestampStyle rel_style = raw_rel == NV_RELATIVE_TIMESTAMP_STYLE_NATURAL
                                                 ? RelativeTimestampStyle::Natural
                                                 : RelativeTimestampStyle::Compact;
    return DateTextData{
        r.i64(NV_TABLE_DATE_TEXT_START_EPOCH_S),
        r.i64(NV_TABLE_DATE_TEXT_TARGET_EPOCH_S),
        mode,
        r.str(NV_TABLE_DATE_TEXT_FALLBACK, scene),
        rel_style,
        r.str(NV_TABLE_DATE_TEXT_TIME_ZONE, scene),
        r.str(NV_TABLE_DATE_TEXT_LOCALE, scene),
    };
  }

 private:
  host::BoundTable table_;
};

/// Zero-allocation stack-buffer resolver matching `nativeview_date_text::DateText::format_into_with_options`.
template <size_t N>
[[nodiscard]] inline std::string_view resolve_view(const DateTextData& data, int64_t effective_epoch_s,
                                                   char (&buf)[N]) noexcept {
  return nv::date_text::resolve_view(data.start_epoch_s, data.target_epoch_s, data.mode, data.relative_style,
                                      data.time_zone, data.locale, data.fallback, effective_epoch_s, buf);
}

/// Deterministic static formatter returning an owning `std::string` via `resolve_view`.
[[nodiscard]] inline std::string format_at(const DateTextData& data, int64_t effective_epoch_s) {
  char buf[128]{};
  return std::string(resolve_view(data, effective_epoch_s, buf));
}

/// Maps font size in px to the AC 1.5 `TextBlock.size` bucket (`docs/design/archive/widgets.md` §3.2 #3):
/// `<= 12`: `small`, `13..15`: `default`, `16..18`: `medium`, `19..24`: `large`, `>= 25`: `extraLarge`.
[[nodiscard]] inline std::string_view map_font_size_bucket(float px) noexcept {
  if (!std::isfinite(px) || px <= 0.0f) return "default";
  if (px <= 12.0f) return "small";
  if (px < 16.0f) return "default";
  if (px < 19.0f) return "medium";
  if (px < 25.0f) return "large";
  return "extraLarge";
}

/// Maps CSS numeric font weight to the AC 1.5 `TextBlock.weight` bucket (`docs/design/archive/widgets.md` §3.2 #3):
/// `<= 300`: `lighter`, `301..599`: `default`, `>= 600`: `bolder`.
[[nodiscard]] constexpr std::string_view map_font_weight_bucket(uint16_t weight) noexcept {
  if (weight <= 300u) return "lighter";
  if (weight < 600u) return "default";
  return "bolder";
}

/// Optional typography and layout hints for AC 1.5 `TextBlock` emission.
struct DateTextEmitOptions {
  std::optional<float> font_size_px;
  std::optional<uint16_t> font_weight;
  std::string_view color{};
  std::string_view horizontal_alignment{};
  bool is_subtle = false;
  /// Adaptive Cards 1.5 rule: always default `wrap` to `true`.
  bool wrap = true;
};

/// Emits an Adaptive Cards 1.5 `TextBlock` with formatted static text at `effective_epoch_s`.
template <JsonSink Sink>
inline void write_adaptive_card_date_text(Sink& sink, const DateTextData& data, int64_t effective_epoch_s,
                                          const DateTextEmitOptions& opts = {}) {
  char buf[64]{};
  const std::string_view formatted = resolve_view(data, effective_epoch_s, buf);
  sink.begin_object();
  sink.key("type");
  sink.str("TextBlock");
  sink.key("text");
  sink.str(formatted);
  sink.key("wrap");
  sink.boolean(opts.wrap);
  if (opts.font_size_px) {
    sink.key("size");
    sink.str(map_font_size_bucket(*opts.font_size_px));
  }
  if (opts.font_weight) {
    sink.key("weight");
    sink.str(map_font_weight_bucket(*opts.font_weight));
  }
  if (!opts.color.empty()) {
    sink.key("color");
    sink.str(opts.color);
  }
  if (!opts.horizontal_alignment.empty()) {
    sink.key("horizontalAlignment");
    sink.str(opts.horizontal_alignment);
  }
  if (opts.is_subtle) {
    sink.key("isSubtle");
    sink.boolean(true);
  }
  sink.end_object();
}

/// Convenience overload decoding `node_index` from a bound `DateTextTable` and `SceneReader`.
template <JsonSink Sink>
inline void write_adaptive_card_date_text(Sink& sink, const host::SceneReader& scene, const DateTextTable& table,
                                          uint32_t node_index, int64_t effective_epoch_s,
                                          const DateTextEmitOptions& opts = {}) {
  write_adaptive_card_date_text(sink, table.at(scene, node_index), effective_epoch_s, opts);
}

}  // namespace nv::date_text::windows
