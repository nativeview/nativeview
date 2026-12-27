// Shared per-node snapshot cache and deterministic zero-alloc formatter for `nv.date_text`
// `PaintComponent` adapters (GTK4, Qt Widgets/Quick, Windows D2D) and Adaptive Cards leaves.
#pragma once

#include <nv/date_text/format_detail.hpp>
#include <nv/host/component_registry.hpp>
#include <nv/host/text_style.hpp>
#include <nv/paint_helpers.hpp>

#include <algorithm>
#include <bit>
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

using host::current_epoch_seconds;

struct DateTextEntry {
  int64_t start_epoch_s = 0;
  int64_t target_epoch_s = 0;
  DateTextMode mode = DateTextMode::Timer;
  RelativeTimestampStyle relative_style = RelativeTimestampStyle::Compact;
  std::string fallback;
  std::string time_zone;
  std::string locale;
  float font_size = 16.0f;
  uint16_t font_weight = 400u;
  uint8_t text_align = NV_TEXT_ALIGN_START;
  host::Rgba color{0xFF000000u};

  [[nodiscard]] bool is_time_varying() const noexcept { return is_time_varying_at(current_epoch_seconds()); }
  [[nodiscard]] bool is_time_varying_at(int64_t now_epoch_s) const noexcept {
    return nv::date_text::is_time_varying_at(start_epoch_s, target_epoch_s, mode, relative_style, time_zone, fallback,
                                             now_epoch_s);
  }
  [[nodiscard]] std::optional<uint64_t> next_change_delay_ms() const noexcept {
    return nv::date_text::next_change_delay_ms(start_epoch_s, target_epoch_s, mode, relative_style, time_zone, fallback,
                                               current_epoch_seconds());
  }

  /// Formats this entry at `now_epoch_s` into an owned `std::string`.
  [[nodiscard]] std::string format_at(int64_t now_epoch_s) const {
    char buf[128]{};
    const std::string_view sv = resolve_view(start_epoch_s, target_epoch_s, mode, relative_style, time_zone, locale,
                                             fallback, now_epoch_s, buf);
    return std::string(sv);
  }

  /// Formats the localized exact local + UTC hover tooltip for the entry's primary anchor epoch.
  [[nodiscard]] std::string format_tooltip() const {
    const int64_t anchor = target_epoch_s != 0 ? target_epoch_s : start_epoch_s;
    if (anchor == 0) return {};
    char buf[128]{};
    return std::string(format_tooltip_view(anchor, time_zone, locale, buf));
  }

  /// Constructs a standalone `DateTextEntry` from Unix epoch milliseconds (floor-divided to seconds).
  [[nodiscard]] static DateTextEntry from_epoch_ms(int64_t start_epoch_ms, int64_t target_epoch_ms,
                                                   DateTextMode mode = DateTextMode::Timer,
                                                   std::string fallback = {},
                                                   RelativeTimestampStyle relative_style = RelativeTimestampStyle::Compact,
                                                   std::string time_zone = {}, std::string locale = {}) {
    const auto floor_div_1000 = [](int64_t ms) noexcept -> int64_t {
      const int64_t q = ms / 1000;
      const int64_t r = ms % 1000;
      return r < 0 ? (q - 1) : q;
    };
    DateTextEntry e{};
    e.start_epoch_s = floor_div_1000(start_epoch_ms);
    e.target_epoch_s = floor_div_1000(target_epoch_ms);
    e.mode = mode;
    e.relative_style = relative_style;
    e.fallback = std::move(fallback);
    e.time_zone = std::move(time_zone);
    e.locale = std::move(locale);
    return e;
  }

  [[nodiscard]] bool operator==(const DateTextEntry& o) const noexcept {
    return start_epoch_s == o.start_epoch_s && target_epoch_s == o.target_epoch_s && mode == o.mode &&
           relative_style == o.relative_style && fallback == o.fallback && time_zone == o.time_zone &&
           locale == o.locale && std::bit_cast<uint32_t>(font_size) == std::bit_cast<uint32_t>(o.font_size) &&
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
      next.relative_style = decoded.relative_style == NV_RELATIVE_TIMESTAMP_STYLE_NATURAL
                                ? RelativeTimestampStyle::Natural
                                : RelativeTimestampStyle::Compact;
      if (decoded.fallback_len > 0u) {
        if (const auto sv = scene.text(decoded.fallback_offset, decoded.fallback_len)) {
          next.fallback.assign(sv->begin(), sv->end());
        }
      }
      if (decoded.time_zone_len > 0u) {
        if (const auto sv = scene.text(decoded.time_zone_offset, decoded.time_zone_len)) {
          next.time_zone.assign(sv->begin(), sv->end());
        }
      }
      if (decoded.locale_len > 0u) {
        if (const auto sv = scene.text(decoded.locale_offset, decoded.locale_len)) {
          next.locale.assign(sv->begin(), sv->end());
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

  /// Side-effect-free liveness check: hosts query this before `invalidate_live_nodes()`, so
  /// expired rows remain live until their final transitioned value has been invalidated/painted.
  [[nodiscard]] bool has_live_nodes() const noexcept { return !live_nodes_.empty(); }
  void invalidate_live_nodes(host::PaintInvalidator invalidator) const noexcept {
    const int64_t now_s = current_epoch_seconds();
    for (auto it = live_nodes_.begin(); it != live_nodes_.end(); ) {
      const uint32_t nid = *it;
      // Always repaint the transitioned value first (e.g. `0:00` or year rollover), then disarm if static.
      invalidator.invalidate(nid);
      const auto eit = entries_.find(nid);
      if (eit == entries_.end() || !eit->second.is_time_varying_at(now_s)) {
        it = live_nodes_.erase(it);
      } else {
        ++it;
      }
    }
  }
  [[nodiscard]] size_t size() const noexcept { return entries_.size(); }
  void clear() noexcept {
    entries_.clear();
    live_nodes_.clear();
  }

 private:
  std::unordered_map<uint32_t, DateTextEntry> entries_;
  mutable std::unordered_set<uint32_t> live_nodes_;
};

}  // namespace nv::date_text
