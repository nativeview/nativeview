// Shared per-node snapshot cache and deterministic zero-alloc formatter for `nv.date_text`
// `PaintComponent` adapters (GTK4, Qt Widgets/Quick, Windows D2D) and Adaptive Cards leaves.
#pragma once

#include "nv_date_text_tables.generated.h"

#include <nv/host/component_registry.hpp>
#include <nv/host/text_style.hpp>
#include <nv/paint_helpers.hpp>

#include <algorithm>
#include <bit>
#include <charconv>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <unordered_map>
#include <unordered_set>

namespace nv::date_text {

/// Formatting mode mirrored from `nativeview_date_text::DateTextMode`.
enum class DateTextMode : uint8_t {
  Timer = NV_DATE_TEXT_MODE_TIMER,
  BoundedCountdown = NV_DATE_TEXT_MODE_BOUNDED_COUNTDOWN,
  Relative = NV_DATE_TEXT_MODE_RELATIVE,
  Time = NV_DATE_TEXT_MODE_TIME,
  Date = NV_DATE_TEXT_MODE_DATE,
  Offset = NV_DATE_TEXT_MODE_OFFSET,
};

struct UtcComponents {
  int64_t year = 1970;
  uint32_t month = 1u;
  uint32_t day = 1u;
  uint32_t hour = 0u;
  uint32_t minute = 0u;
  uint32_t second = 0u;
};

/// Howard Hinnant's civil-from-days algorithm with Euclidean division (overflow-safe `INT64_MIN..MAX`).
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

/// Zero-allocation stack-buffer resolver matching `nativeview_date_text::DateText::format_into`.
[[nodiscard]] inline std::string_view resolve_view(int64_t start_epoch_s, int64_t target_epoch_s, DateTextMode mode,
                                                   std::string_view fallback, int64_t effective_epoch_s,
                                                   char (&buf)[64]) noexcept {
  detail::StackBuf out{buf, sizeof(buf), 0u};
  switch (mode) {
    case DateTextMode::Timer: {
      if (target_epoch_s != 0) {
        detail::append_hms(out, detail::abs_epoch_diff(target_epoch_s, effective_epoch_s));
      } else if (start_epoch_s != 0) {
        detail::append_hms(out, detail::clamped_epoch_diff(effective_epoch_s, start_epoch_s));
      } else if (!fallback.empty()) {
        return fallback;
      } else {
        return "0:00";
      }
      return out.view();
    }
    case DateTextMode::BoundedCountdown: {
      if (target_epoch_s == 0 && start_epoch_s == 0) {
        return fallback.empty() ? std::string_view("0:00") : fallback;
      }
      const int64_t effective_now =
          (start_epoch_s != 0 && effective_epoch_s < start_epoch_s) ? start_epoch_s : effective_epoch_s;
      detail::append_hms(out, detail::clamped_epoch_diff(target_epoch_s, effective_now));
      return out.view();
    }
    case DateTextMode::Relative: {
      if (target_epoch_s == 0 && !fallback.empty()) return fallback;
      detail::append_compact_duration(out, detail::abs_epoch_diff(target_epoch_s, effective_epoch_s));
      return out.view();
    }
    case DateTextMode::Offset: {
      if (target_epoch_s == 0 && !fallback.empty()) return fallback;
      if (target_epoch_s == effective_epoch_s) return "now";
      out.push_back(target_epoch_s > effective_epoch_s ? '+' : '-');
      detail::append_compact_duration(out, detail::abs_epoch_diff(target_epoch_s, effective_epoch_s));
      return out.view();
    }
    case DateTextMode::Time: {
      if (target_epoch_s == 0 && !fallback.empty()) return fallback;
      const UtcComponents c = utc_components(target_epoch_s);
      detail::append_2d(out, c.hour);
      out.push_back(':');
      detail::append_2d(out, c.minute);
      return out.view();
    }
    case DateTextMode::Date: {
      if (target_epoch_s == 0 && !fallback.empty()) return fallback;
      const UtcComponents c = utc_components(target_epoch_s);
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

/// Whether the text `resolve_view` renders for these fields changes with the clock (a running
/// timer or countdown, a relative / offset time; never a fixed time or date or a fallback).
[[nodiscard]] constexpr bool time_varying(int64_t start_epoch_s, int64_t target_epoch_s, DateTextMode mode,
                                          std::string_view fallback) noexcept {
  switch (mode) {
    case DateTextMode::Timer:
    case DateTextMode::BoundedCountdown: return target_epoch_s != 0 || start_epoch_s != 0;
    case DateTextMode::Relative:
    case DateTextMode::Offset: return target_epoch_s != 0 || fallback.empty();
    case DateTextMode::Time:
    case DateTextMode::Date: return false;
  }
  return false;
}

using host::current_epoch_seconds;

struct DateTextEntry {
  int64_t start_epoch_s = 0;
  int64_t target_epoch_s = 0;
  DateTextMode mode = DateTextMode::Timer;
  std::string fallback;
  float font_size = 16.0f;
  uint16_t font_weight = 400u;
  uint8_t text_align = NV_TEXT_ALIGN_START;
  host::Rgba color{0xFF000000u};

  [[nodiscard]] bool is_time_varying() const noexcept {
    return time_varying(start_epoch_s, target_epoch_s, mode, fallback);
  }

  /// Formats this entry at `now_epoch_s` into an owned `std::string`.
  [[nodiscard]] std::string format_at(int64_t now_epoch_s) const {
    char buf[64]{};
    const std::string_view sv =
        resolve_view(start_epoch_s, target_epoch_s, mode, fallback, now_epoch_s, buf);
    return std::string(sv);
  }

  /// Constructs a standalone `DateTextEntry` from Unix epoch milliseconds (floor-divided to seconds).
  [[nodiscard]] static DateTextEntry from_epoch_ms(int64_t start_epoch_ms, int64_t target_epoch_ms,
                                                   DateTextMode mode = DateTextMode::Timer,
                                                   std::string fallback = {}) {
    const auto floor_div_1000 = [](int64_t ms) noexcept -> int64_t {
      const int64_t q = ms / 1000;
      const int64_t r = ms % 1000;
      return r < 0 ? (q - 1) : q;
    };
    DateTextEntry e{};
    e.start_epoch_s = floor_div_1000(start_epoch_ms);
    e.target_epoch_s = floor_div_1000(target_epoch_ms);
    e.mode = mode;
    e.fallback = std::move(fallback);
    return e;
  }

  [[nodiscard]] bool operator==(const DateTextEntry& o) const noexcept {
    return start_epoch_s == o.start_epoch_s && target_epoch_s == o.target_epoch_s && mode == o.mode &&
           fallback == o.fallback && std::bit_cast<uint32_t>(font_size) == std::bit_cast<uint32_t>(o.font_size) &&
           font_weight == o.font_weight && text_align == o.text_align && color == o.color;
  }
};

inline constexpr float kMinFontSizePx = 1.0f;
inline constexpr float kMaxFontSizePx = 4096.0f;

[[nodiscard]] inline float resolve_font_size(const DateTextEntry& entry, float h) noexcept {
  if (std::isfinite(entry.font_size) && entry.font_size > 0.0f) {
    return std::clamp(entry.font_size, kMinFontSizePx, kMaxFontSizePx);
  }
  const float fallback = std::isfinite(h) ? h * 0.65f : 16.0f;
  return std::clamp(fallback, 10.0f, 28.0f);
}

class DateTextPaintState {
 public:
  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     host::PaintInvalidator invalidator, bool full) {
    const auto drop_owner = [&](uint32_t nid) {
      live_nodes_.erase(nid);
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
      const NvDateTextRow decoded = nv_decode_date_text_row(table, *row);
      DateTextEntry next{};
      next.start_epoch_s = decoded.start_epoch_s;
      next.target_epoch_s = decoded.target_epoch_s;
      next.mode = decoded.mode <= NV_DATE_TEXT_MODE_OFFSET ? static_cast<DateTextMode>(decoded.mode) : DateTextMode::Timer;
      if (decoded.fallback_len > 0u) {
        if (const auto sv = scene.text(decoded.fallback_offset, decoded.fallback_len)) {
          next.fallback.assign(sv->begin(), sv->end());
        }
      }
      const host::TextStyle ts = host::resolve_inherited_text_style(scene, tables.typography, idx);
      next.font_size = ts.font_size;
      next.font_weight = ts.font_weight;
      next.text_align = ts.text_align;
      next.color = host::Rgba{ts.color};

      if (next.is_time_varying()) live_nodes_.insert(nid);
      else live_nodes_.erase(nid);

      auto [it, inserted] = entries_.try_emplace(nid);
      if (inserted || !(it->second == next)) {
        it->second = std::move(next);
        invalidator.invalidate(nid);
      }
    }
  }

  [[nodiscard]] const DateTextEntry* find(uint32_t node_id) const noexcept {
    const auto it = entries_.find(node_id);
    return it == entries_.end() ? nullptr : &it->second;
  }

  [[nodiscard]] bool has_live_nodes() const noexcept { return !live_nodes_.empty(); }
  void invalidate_live_nodes(host::PaintInvalidator invalidator) const noexcept {
    for (const uint32_t nid : live_nodes_) invalidator.invalidate(nid);
  }
  [[nodiscard]] size_t size() const noexcept { return entries_.size(); }
  void clear() noexcept {
    entries_.clear();
    live_nodes_.clear();
  }

 private:
  std::unordered_map<uint32_t, DateTextEntry> entries_;
  std::unordered_set<uint32_t> live_nodes_;
};

}  // namespace nv::date_text
