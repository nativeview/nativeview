// `nve.date_text` Windows / Adaptive Cards 1.5 leaf: decodes `nve.date_text` rows, formats
// deterministic static text at `effective_epoch_s` matching `nve-date-text` (overflow-safe across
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

#include <nve/date_text/nve_date_text_tables.generated.h>
#include <nve/host/bound_table.hpp>
#include <nve/host/scene_reader.hpp>

namespace nve::date_text::windows {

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

/// Formatting mode mirrored from `nve_date_text::DateTextMode`.
enum class DateTextMode : uint8_t {
  Timer = NVE_DATE_TEXT_MODE_TIMER,
  BoundedCountdown = NVE_DATE_TEXT_MODE_BOUNDED_COUNTDOWN,
  Relative = NVE_DATE_TEXT_MODE_RELATIVE,
  Time = NVE_DATE_TEXT_MODE_TIME,
  Date = NVE_DATE_TEXT_MODE_DATE,
  Offset = NVE_DATE_TEXT_MODE_OFFSET,
};

/// Decoded `nve.date_text` row.
struct DateTextData {
  int64_t start_epoch_s = 0;
  int64_t target_epoch_s = 0;
  DateTextMode mode = DateTextMode::Timer;
  std::string_view fallback{};
};

/// `nve.date_text` table reader bound to one `SceneReader`.
class DateTextTable {
 public:
  void bind(const host::SceneReader& scene) noexcept { table_.bind(scene, NVE_TABLE_DATE_TEXT_DESC); }
  [[nodiscard]] bool has(uint32_t index) const noexcept { return table_.has(index); }

  [[nodiscard]] DateTextData at(const host::SceneReader& scene, uint32_t index) const noexcept {
    const host::RowRef r = table_.at(index);
    const uint32_t raw_mode = r.bits(NVE_TABLE_DATE_TEXT_MODE);
    const DateTextMode mode = raw_mode <= NVE_DATE_TEXT_MODE_OFFSET
                                  ? static_cast<DateTextMode>(raw_mode)
                                  : DateTextMode::Timer;
    return DateTextData{
        r.i64(NVE_TABLE_DATE_TEXT_START_EPOCH_S),
        r.i64(NVE_TABLE_DATE_TEXT_TARGET_EPOCH_S),
        mode,
        r.str(NVE_TABLE_DATE_TEXT_FALLBACK, scene),
    };
  }

 private:
  host::BoundTable table_;
};

/// Broken-down UTC calendar + clock components.
struct UtcComponents {
  int64_t year = 1970;
  uint32_t month = 1u;
  uint32_t day = 1u;
  uint32_t hour = 0u;
  uint32_t minute = 0u;
  uint32_t second = 0u;
};

/// Converts arbitrary `int64_t` Unix `epoch_s` into UTC components using Howard Hinnant's exact
/// civil-from-days algorithm with Euclidean division (overflow-safe for `INT64_MIN..INT64_MAX`).
[[nodiscard]] constexpr UtcComponents utc_components(int64_t epoch_s) noexcept {
  constexpr int64_t kSecsPerDay = 86400;
  int64_t days = epoch_s / kSecsPerDay;
  int64_t rem = epoch_s % kSecsPerDay;
  if (rem < 0) {
    rem += kSecsPerDay;
    days -= 1;
  }
  const uint32_t secs_of_day = static_cast<uint32_t>(rem);
  const uint32_t hour = secs_of_day / 3600u;
  const uint32_t minute = (secs_of_day % 3600u) / 60u;
  const uint32_t second = secs_of_day % 60u;

  // `|days| <= ~1.067e14`, so `days + 719468` never overflows `int64_t`.
  const int64_t z = days + 719468;
  constexpr int64_t kDaysPerEra = 146097;
  int64_t era = z / kDaysPerEra;
  int64_t doe_s = z % kDaysPerEra;
  if (doe_s < 0) {
    doe_s += kDaysPerEra;
    era -= 1;
  }
  const uint64_t doe = static_cast<uint64_t>(doe_s);
  const uint64_t yoe = (doe - doe / 1460u + doe / 36524u - doe / 146096u) / 365u;
  const int64_t y = static_cast<int64_t>(yoe) + era * 400;
  const uint64_t doy = doe - (365u * yoe + yoe / 4u - yoe / 100u);
  const uint64_t mp = (5u * doy + 2u) / 153u;
  const uint32_t day = static_cast<uint32_t>(doy - (153u * mp + 2u) / 5u + 1u);
  const uint32_t month = static_cast<uint32_t>(mp < 10u ? mp + 3u : mp - 9u);
  const int64_t year = y + (month <= 2u ? 1 : 0);
  return UtcComponents{year, month, day, hour, minute, second};
}

namespace detail {

[[nodiscard]] constexpr uint64_t abs_epoch_diff(int64_t a, int64_t b) noexcept {
  return a >= b ? (static_cast<uint64_t>(a) - static_cast<uint64_t>(b))
                : (static_cast<uint64_t>(b) - static_cast<uint64_t>(a));
}

[[nodiscard]] constexpr uint64_t clamped_epoch_diff(int64_t a, int64_t b) noexcept {
  return a > b ? (static_cast<uint64_t>(a) - static_cast<uint64_t>(b)) : 0u;
}

struct StackBuf {
  char* data = nullptr;
  size_t cap = 0u;
  size_t len = 0u;

  void push_back(char c) noexcept {
    if (len < cap) data[len++] = c;
  }
  void append(const char* p, size_t n) noexcept {
    const size_t avail = cap - len;
    const size_t take = n < avail ? n : avail;
    for (size_t i = 0u; i < take; ++i) data[len++] = p[i];
  }
  void append(std::string_view sv) noexcept { append(sv.data(), sv.size()); }
  [[nodiscard]] std::string_view view() const noexcept { return std::string_view(data, len); }
};

inline void append_u64(StackBuf& out, uint64_t v) noexcept {
  char buf[24]{};
  const auto res = std::to_chars(buf, buf + sizeof(buf), v);
  out.append(buf, static_cast<size_t>(res.ptr - buf));
}

inline void append_2d(StackBuf& out, uint32_t v) noexcept {
  const char d[2] = {static_cast<char>('0' + (v / 10u) % 10u), static_cast<char>('0' + (v % 10u))};
  out.append(d, 2u);
}

inline void append_year4(StackBuf& out, int64_t year) noexcept {
  uint64_t mag = 0u;
  if (year < 0) {
    out.push_back('-');
    mag = 0u - static_cast<uint64_t>(year);
  } else {
    mag = static_cast<uint64_t>(year);
  }
  char buf[24]{};
  const auto res = std::to_chars(buf, buf + sizeof(buf), mag);
  const size_t len = static_cast<size_t>(res.ptr - buf);
  for (size_t pad = len; pad < 4u; ++pad) out.push_back('0');
  out.append(buf, len);
}

inline void append_hms(StackBuf& out, uint64_t total_secs) noexcept {
  const uint64_t hours = total_secs / 3600u;
  const uint32_t mins = static_cast<uint32_t>((total_secs % 3600u) / 60u);
  const uint32_t secs = static_cast<uint32_t>(total_secs % 60u);
  if (hours > 0u) {
    append_u64(out, hours);
    out.push_back(':');
    append_2d(out, mins);
    out.push_back(':');
    append_2d(out, secs);
  } else {
    append_u64(out, mins);
    out.push_back(':');
    append_2d(out, secs);
  }
}

inline void append_compact_duration(StackBuf& out, uint64_t total_secs) noexcept {
  if (total_secs == 0u) {
    out.append("0s");
  } else if (total_secs < 60u) {
    append_u64(out, total_secs);
    out.push_back('s');
  } else if (total_secs < 3600u) {
    const uint64_t mins = total_secs / 60u;
    const uint64_t secs = total_secs % 60u;
    append_u64(out, mins);
    out.push_back('m');
    if (secs != 0u) {
      out.push_back(' ');
      append_u64(out, secs);
      out.push_back('s');
    }
  } else if (total_secs < 86400u) {
    const uint64_t hours = total_secs / 3600u;
    const uint64_t mins = (total_secs % 3600u) / 60u;
    append_u64(out, hours);
    out.push_back('h');
    if (mins != 0u) {
      out.push_back(' ');
      append_u64(out, mins);
      out.push_back('m');
    }
  } else {
    const uint64_t days = total_secs / 86400u;
    const uint64_t hours = (total_secs % 86400u) / 3600u;
    append_u64(out, days);
    out.push_back('d');
    if (hours != 0u) {
      out.push_back(' ');
      append_u64(out, hours);
      out.push_back('h');
    }
  }
}

}  // namespace detail

/// Zero-allocation stack-buffer resolver matching `nve_date_text::DateText::format_into` across
/// all 6 modes, negative years, fallback overrides, and `INT64_MIN..INT64_MAX` extremes.
/// Borrows `data.fallback` verbatim (zero heap allocations for arbitrary-length fallbacks) and
/// formats computed strings into `buf` (max computed length is 22 bytes).
[[nodiscard]] inline std::string_view resolve_view(const DateTextData& data, int64_t effective_epoch_s,
                                                   char (&buf)[64]) noexcept {
  detail::StackBuf out{buf, sizeof(buf), 0u};
  switch (data.mode) {
    case DateTextMode::Timer: {
      if (data.target_epoch_s != 0) {
        detail::append_hms(out, detail::abs_epoch_diff(data.target_epoch_s, effective_epoch_s));
      } else if (data.start_epoch_s != 0) {
        detail::append_hms(out, detail::clamped_epoch_diff(effective_epoch_s, data.start_epoch_s));
      } else if (!data.fallback.empty()) {
        return data.fallback;
      } else {
        return "0:00";
      }
      return out.view();
    }
    case DateTextMode::BoundedCountdown: {
      if (data.target_epoch_s == 0 && data.start_epoch_s == 0) {
        return data.fallback.empty() ? std::string_view("0:00") : data.fallback;
      }
      const int64_t effective_now =
          (data.start_epoch_s != 0 && effective_epoch_s < data.start_epoch_s) ? data.start_epoch_s : effective_epoch_s;
      detail::append_hms(out, detail::clamped_epoch_diff(data.target_epoch_s, effective_now));
      return out.view();
    }
    case DateTextMode::Relative: {
      if (data.target_epoch_s == 0 && !data.fallback.empty()) {
        return data.fallback;
      }
      detail::append_compact_duration(out, detail::abs_epoch_diff(data.target_epoch_s, effective_epoch_s));
      return out.view();
    }
    case DateTextMode::Offset: {
      if (data.target_epoch_s == 0 && !data.fallback.empty()) {
        return data.fallback;
      }
      if (data.target_epoch_s == effective_epoch_s) {
        return "now";
      }
      out.push_back(data.target_epoch_s > effective_epoch_s ? '+' : '-');
      detail::append_compact_duration(out, detail::abs_epoch_diff(data.target_epoch_s, effective_epoch_s));
      return out.view();
    }
    case DateTextMode::Time: {
      if (data.target_epoch_s == 0 && !data.fallback.empty()) {
        return data.fallback;
      }
      const UtcComponents c = utc_components(data.target_epoch_s);
      detail::append_2d(out, c.hour);
      out.push_back(':');
      detail::append_2d(out, c.minute);
      return out.view();
    }
    case DateTextMode::Date: {
      if (data.target_epoch_s == 0 && !data.fallback.empty()) {
        return data.fallback;
      }
      const UtcComponents c = utc_components(data.target_epoch_s);
      detail::append_year4(out, c.year);
      out.push_back('-');
      detail::append_2d(out, c.month);
      out.push_back('-');
      detail::append_2d(out, c.day);
      return out.view();
    }
  }
  return "0:00";
}

/// Deterministic static formatter returning an owning `std::string` via `resolve_view`.
[[nodiscard]] inline std::string format_at(const DateTextData& data, int64_t effective_epoch_s) {
  char buf[64]{};
  return std::string(resolve_view(data, effective_epoch_s, buf));
}

/// Maps font size in px to the AC 1.5 `TextBlock.size` bucket (`docs/design/widgets.md` §3.2 #3):
/// `<= 12`: `small`, `13..15`: `default`, `16..18`: `medium`, `19..24`: `large`, `>= 25`: `extraLarge`.
[[nodiscard]] inline std::string_view map_font_size_bucket(float px) noexcept {
  if (!std::isfinite(px) || px <= 0.0f) return "default";
  if (px <= 12.0f) return "small";
  if (px < 16.0f) return "default";
  if (px < 19.0f) return "medium";
  if (px < 25.0f) return "large";
  return "extraLarge";
}

/// Maps CSS numeric font weight to the AC 1.5 `TextBlock.weight` bucket (`docs/design/widgets.md` §3.2 #3):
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

}  // namespace nve::date_text::windows
