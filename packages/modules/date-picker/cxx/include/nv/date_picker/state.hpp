// Shared C++20 `nv.date_picker` state decoder, packed `YYYYMMDD` Gregorian calendar math,
// zero-allocation ISO-8601 formatter/parser, generated policy accessors, and fallback trigger
// geometry for desktop native leaves (GTK4 `GtkMenuButton` + `GtkPopover` + `GtkCalendar`, Qt
// Widgets `QDateEdit` / Quick `QQuickPaintedItem`, Windows Win32 `DATETIMEPICK_CLASSW` / D2D).
//
// Zero hand-copied constants: every default dimension and color comes directly from generated
// `nv_date_picker_policy.generated.h` (`DATE_PICKER_POLICY`).
#pragma once

#include <nv/date_picker/nv_date_picker_policy.generated.h>
#include <nv/date_picker/nv_date_picker_tables.generated.h>

#include <nv/host/component_registry.hpp>
#include <nv/host/leaf_measure.hpp>
#include <nv/host/scene_nodes.hpp>
#include <nv/paint_helpers.hpp>

#include <algorithm>
#include <cstdint>
#include <limits>
#include <optional>
#include <string>
#include <string_view>
#include <utility>

namespace nv::date_picker {

/// Packed civil date sentinel meaning unset / no date selected (`0`).
inline constexpr int32_t kDateNone = 0;
/// Minimum supported Gregorian civil year (`1`).
inline constexpr int32_t kMinYear = 1;
/// Maximum supported Gregorian civil year (`9999`).
inline constexpr int32_t kMaxYear = 9999;

[[nodiscard]] constexpr float policy_default_width_px() noexcept {
  return static_cast<float>(NV_DATE_PICKER_DEFAULT_WIDTH_PX);
}
[[nodiscard]] constexpr float policy_default_height_px() noexcept {
  return static_cast<float>(NV_DATE_PICKER_DEFAULT_HEIGHT_PX);
}
[[nodiscard]] constexpr float policy_min_width_px() noexcept {
  return static_cast<float>(NV_DATE_PICKER_MIN_WIDTH_PX);
}
[[nodiscard]] constexpr float policy_corner_radius_px() noexcept {
  return static_cast<float>(NV_DATE_PICKER_CORNER_RADIUS_PX);
}
[[nodiscard]] constexpr float policy_padding_x_px() noexcept {
  return static_cast<float>(NV_DATE_PICKER_PADDING_X_PX);
}
[[nodiscard]] constexpr float policy_icon_size_px() noexcept {
  return static_cast<float>(NV_DATE_PICKER_ICON_SIZE_PX);
}
[[nodiscard]] constexpr host::Rgba policy_bg_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_DATE_PICKER_BG_RGBA)};
}
[[nodiscard]] constexpr host::Rgba policy_border_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_DATE_PICKER_BORDER_RGBA)};
}
[[nodiscard]] constexpr host::Rgba policy_text_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_DATE_PICKER_TEXT_RGBA)};
}
[[nodiscard]] constexpr host::Rgba policy_placeholder_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_DATE_PICKER_PLACEHOLDER_RGBA)};
}
[[nodiscard]] constexpr host::Rgba policy_dark_bg_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_DATE_PICKER_DARK_BG_RGBA)};
}
[[nodiscard]] constexpr host::Rgba policy_dark_border_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_DATE_PICKER_DARK_BORDER_RGBA)};
}
[[nodiscard]] constexpr host::Rgba policy_dark_text_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_DATE_PICKER_DARK_TEXT_RGBA)};
}
[[nodiscard]] constexpr host::Rgba policy_dark_placeholder_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_DATE_PICKER_DARK_PLACEHOLDER_RGBA)};
}
[[nodiscard]] constexpr host::Rgba policy_tint_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_DATE_PICKER_TINT_RGBA)};
}
[[nodiscard]] constexpr float policy_disabled_alpha() noexcept {
  return static_cast<float>(NV_DATE_PICKER_DISABLED_ALPHA_PCT) / 100.0f;
}

/// Intrinsic `nv/host/leaf_measure.hpp` helper matching Rust `DatePickerMeasureHook`.
[[nodiscard]] inline bool measure_date_picker_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h,
                                                   float default_w = policy_default_width_px(),
                                                   float default_h = policy_default_height_px(),
                                                   float min_w = policy_min_width_px()) noexcept {
  return host::leaf_measure_clamped_box(input, default_w, default_h, min_w, out_w, out_h);
}

/// Unpacked Gregorian civil date `(year, month, day)`.
struct CivilDate {
  int32_t year = 0;
  uint8_t month = 0u;
  uint8_t day = 0u;

  friend constexpr bool operator==(const CivilDate&, const CivilDate&) noexcept = default;
};

/// Returns `true` when Gregorian `year` is a leap year (matches Rust `is_leap_year`).
[[nodiscard]] constexpr bool is_leap_year(int32_t year) noexcept {
  return (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0);
}

/// Returns the number of days in `(year, month)`, or `0` when `month` is outside `1..=12`.
[[nodiscard]] constexpr uint8_t days_in_month(int32_t year, uint8_t month) noexcept {
  switch (month) {
    case 1:
    case 3:
    case 5:
    case 7:
    case 8:
    case 10:
    case 12: return 31u;
    case 4:
    case 6:
    case 9:
    case 11: return 30u;
    case 2: return is_leap_year(year) ? 29u : 28u;
    default: return 0u;
  }
}

/// Packs a validated Gregorian civil date `(year, month, day)` into `YYYYMMDD`.
[[nodiscard]] constexpr std::optional<int32_t> pack_date(int32_t year, uint8_t month, uint8_t day) noexcept {
  if (year < kMinYear || year > kMaxYear || month < 1u || month > 12u) return std::nullopt;
  const uint8_t dim = days_in_month(year, month);
  if (day < 1u || day > dim) return std::nullopt;
  return year * 10000 + static_cast<int32_t>(month) * 100 + static_cast<int32_t>(day);
}

/// Unpacks a validated `YYYYMMDD` integer into `CivilDate`, rejecting `kDateNone` (`0`) and invalid dates.
[[nodiscard]] constexpr std::optional<CivilDate> unpack_date(int32_t packed) noexcept {
  if (packed <= 0) return std::nullopt;
  const int32_t year = packed / 10000;
  const auto month = static_cast<uint8_t>((packed / 100) % 100);
  const auto day = static_cast<uint8_t>(packed % 100);
  const auto canonical = pack_date(year, month, day);
  if (!canonical || *canonical != packed) return std::nullopt;
  return CivilDate{year, month, day};
}

/// Normalizes `(min, max)` into valid ordered bounds `(lo, hi)`, replacing invalid inputs with `kDateNone`.
[[nodiscard]] constexpr std::pair<int32_t, int32_t> normalize_date_bounds(int32_t min, int32_t max) noexcept {
  const int32_t lo = unpack_date(min).has_value() ? min : kDateNone;
  const int32_t hi = unpack_date(max).has_value() ? max : kDateNone;
  if (lo != kDateNone && hi != kDateNone && lo > hi) return {hi, lo};
  return {lo, hi};
}

/// Clamps `val` to normalized `[min, max]` bounds, returning `kDateNone` when `val` is unset or invalid.
[[nodiscard]] constexpr int32_t clamp_date(int32_t val, int32_t min, int32_t max) noexcept {
  if (!unpack_date(val).has_value()) return kDateNone;
  const auto [lo, hi] = normalize_date_bounds(min, max);
  int32_t out = val;
  if (lo != kDateNone && out < lo) out = lo;
  if (hi != kDateNone && out > hi) out = hi;
  return out;
}

/// Formats a valid packed `YYYYMMDD` date into `buf` as ISO-8601 `"YYYY-MM-DD"` with zero allocations.
[[nodiscard]] inline std::optional<std::string_view> format_iso_date(int32_t packed, char (&buf)[10]) noexcept {
  const auto civil = unpack_date(packed);
  if (!civil) return std::nullopt;
  const auto y = static_cast<uint32_t>(civil->year);
  buf[0] = static_cast<char>('0' + ((y / 1000u) % 10u));
  buf[1] = static_cast<char>('0' + ((y / 100u) % 10u));
  buf[2] = static_cast<char>('0' + ((y / 10u) % 10u));
  buf[3] = static_cast<char>('0' + (y % 10u));
  buf[4] = '-';
  buf[5] = static_cast<char>('0' + (civil->month / 10u));
  buf[6] = static_cast<char>('0' + (civil->month % 10u));
  buf[7] = '-';
  buf[8] = static_cast<char>('0' + (civil->day / 10u));
  buf[9] = static_cast<char>('0' + (civil->day % 10u));
  return std::string_view(buf, 10u);
}

/// Formats a valid packed `YYYYMMDD` date as an owned ISO `"YYYY-MM-DD"` string (empty when unset/invalid).
[[nodiscard]] inline std::string format_iso_date_string(int32_t packed) {
  char buf[10]{};
  if (const auto s = format_iso_date(packed, buf)) return std::string(*s);
  return {};
}

/// Strictly parses ISO-8601 `"YYYY-MM-DD"` into a validated packed `YYYYMMDD` integer.
[[nodiscard]] constexpr std::optional<int32_t> parse_iso_date(std::string_view s) noexcept {
  if (s.size() != 10u || s[4] != '-' || s[7] != '-') return std::nullopt;
  const auto digit = [&](size_t idx) noexcept -> int32_t {
    const char c = s[idx];
    return (c >= '0' && c <= '9') ? static_cast<int32_t>(c - '0') : -1;
  };
  const int32_t y0 = digit(0), y1 = digit(1), y2 = digit(2), y3 = digit(3);
  const int32_t m0 = digit(5), m1 = digit(6);
  const int32_t d0 = digit(8), d1 = digit(9);
  if (y0 < 0 || y1 < 0 || y2 < 0 || y3 < 0 || m0 < 0 || m1 < 0 || d0 < 0 || d1 < 0) return std::nullopt;
  const int32_t year = y0 * 1000 + y1 * 100 + y2 * 10 + y3;
  const auto month = static_cast<uint8_t>(m0 * 10 + m1);
  const auto day = static_cast<uint8_t>(d0 * 10 + d1);
  return pack_date(year, month, day);
}

/// Encodes a packed civil date into `payload[0]` (`0` for unset/invalid, else validated `YYYYMMDD`).
[[nodiscard]] constexpr uint32_t encode_date_payload(int32_t packed) noexcept {
  return unpack_date(packed).has_value() ? static_cast<uint32_t>(packed) : 0u;
}

/// Decodes `payload[0]` into `kDateNone` (`0`), a valid `YYYYMMDD` date, or `nullopt` if corrupt.
[[nodiscard]] constexpr std::optional<int32_t> decode_date_payload(uint32_t word) noexcept {
  if (word == 0u) return kDateNone;
  if (word <= static_cast<uint32_t>(std::numeric_limits<int32_t>::max())) {
    const auto packed = static_cast<int32_t>(word);
    if (unpack_date(packed).has_value()) return packed;
  }
  return std::nullopt;
}

/// Lightweight per-node paint snapshot for Qt Quick and Windows Direct2D fallback painters.
struct DatePickerEntry {
  int32_t value = kDateNone;
  std::string placeholder;
  bool disabled = false;
  bool rtl = false;
  std::optional<host::Rgba> tint;
  host::ControlStyleOverrides style;
  bool defer_to_children = false;

  friend bool operator==(const DatePickerEntry&, const DatePickerEntry&) = default;
};

/// Resolved fallback trigger geometry for `nv.date_picker` (box + RTL-mirrored calendar glyph).
struct DatePickerGeometry {
  host::TriggerBoxLayout box;
  bool draw_icon = false;
  float body_x = 0.0f, body_y = 0.0f, body_w = 0.0f, body_h = 0.0f;
  float body_radius = 1.0f;
  float stroke_width = 1.0f;
  float bar_y = 0.0f;
  float ring_top = 0.0f, ring_bot = 0.0f, ring_lx = 0.0f, ring_rx = 0.0f;
  float dot_r = 0.75f;
  float dot_x[2]{};
  float dot_y[2]{};
};

[[nodiscard]] inline std::optional<DatePickerGeometry> compute_date_picker_geometry(const DatePickerEntry& entry,
                                                                                    float w, float h) noexcept {
  const bool is_placeholder = !unpack_date(entry.value).has_value();
  const auto box = host::compute_trigger_box_layout(
      w, h, entry.defer_to_children, entry.disabled, entry.rtl, is_placeholder, entry.tint, entry.style,
      policy_corner_radius_px(), policy_padding_x_px(), policy_icon_size_px(), 0.6f, policy_bg_color(),
      policy_border_color(), policy_text_color(), policy_placeholder_color(), policy_disabled_alpha());
  if (!box) return std::nullopt;

  DatePickerGeometry g{};
  g.box = *box;
  if (box->icon_size >= 6.0f) {
    const float sz = box->icon_size;
    const float half = sz * 0.5f;
    g.draw_icon = true;
    g.body_x = box->icon_cx - half;
    g.body_y = box->icon_cy - half + sz * 0.08f;
    g.body_w = sz;
    g.body_h = sz * 0.84f;
    g.stroke_width = std::clamp(sz * 0.09f, 1.0f, 2.0f);
    g.body_radius = std::max(sz * 0.14f, 1.0f);
    g.bar_y = g.body_y + g.body_h * 0.32f;
    g.ring_top = box->icon_cy - half;
    g.ring_bot = g.body_y + sz * 0.14f;
    g.ring_lx = g.body_x + sz * 0.28f;
    g.ring_rx = g.body_x + sz * 0.72f;
    g.dot_r = std::max(sz * 0.065f, 0.75f);
    g.dot_x[0] = g.body_x + sz * 0.34f;
    g.dot_x[1] = g.body_x + sz * 0.66f;
    g.dot_y[0] = g.bar_y + (g.body_h * 0.68f) * 0.35f;
    g.dot_y[1] = g.bar_y + (g.body_h * 0.68f) * 0.72f;
  }
  return g;
}

/// Fully resolved state and style overrides for one `nv.date_picker` node.
struct DatePickerResolvedState {
  int32_t value = kDateNone;
  int32_t min = kDateNone;
  int32_t max = kDateNone;
  bool disabled = false;
  bool core_disabled = false;
  bool rtl = false;
  std::string placeholder;
  std::string label;
  std::optional<host::Rgba> tint;
  bool has_visual_children = false;
  host::ControlStyleOverrides style;

  [[nodiscard]] constexpr bool effective_disabled() const noexcept { return disabled || core_disabled; }
  [[nodiscard]] constexpr bool defer_to_children() const noexcept { return has_visual_children; }
  [[nodiscard]] constexpr std::pair<int32_t, int32_t> normalized_bounds() const noexcept {
    return normalize_date_bounds(min, max);
  }
  [[nodiscard]] constexpr int32_t clamped_value() const noexcept { return clamp_date(value, min, max); }

  /// Returns `(text, is_placeholder)` using stack `iso_buf` for zero-alloc ISO formatting.
  [[nodiscard]] std::pair<std::string_view, bool> display_text(char (&iso_buf)[10]) const noexcept {
    if (const auto iso = format_iso_date(clamped_value(), iso_buf)) {
      return {*iso, false};
    }
    return {placeholder, true};
  }

  [[nodiscard]] DatePickerEntry to_paint_entry() const {
    return DatePickerEntry{
        clamped_value(),
        placeholder,
        effective_disabled(),
        rtl,
        tint,
        style,
        has_visual_children,
    };
  }

  friend bool operator==(const DatePickerResolvedState&, const DatePickerResolvedState&) = default;
};

/// Resolves one `nv.date_picker` node's fields, normalized bounds, ancestor disabled state,
/// `Visual`/`Typography` overrides, and `has_visual_children` deferral flag into `out`.
[[nodiscard]] inline bool resolve_date_picker_state(const host::SceneReader& scene, const host::SceneTables& tables,
                                                    const host::TableReader& dp_table, uint32_t node_index,
                                                    DatePickerResolvedState& out) {
  const std::optional<uint32_t> row_idx = dp_table.row_of_node(node_index);
  if (!row_idx) return false;

  const host::RowRef r(&dp_table, *row_idx, &NV_TABLE_DATE_PICKER_DESC);
  out = DatePickerResolvedState{};
  const auto [lo, hi] = normalize_date_bounds(r.i32(NV_TABLE_DATE_PICKER_MIN), r.i32(NV_TABLE_DATE_PICKER_MAX));
  out.min = lo;
  out.max = hi;
  out.value = clamp_date(r.i32(NV_TABLE_DATE_PICKER_VALUE), lo, hi);
  out.disabled = r.boolean(NV_TABLE_DATE_PICKER_DISABLED);
  out.placeholder.assign(r.str(NV_TABLE_DATE_PICKER_PLACEHOLDER, scene));
  out.label.assign(r.str(NV_TABLE_DATE_PICKER_LABEL, scene));
  out.tint = r.opt_color(NV_TABLE_DATE_PICKER_TINT);
  out.rtl = scene.is_rtl(node_index);
  out.has_visual_children = host::has_visual_children(scene, node_index);
  out.core_disabled = host::is_subtree_disabled(scene, tables.interaction, node_index);
  host::read_control_style_overrides(scene, tables, node_index, out.style);
  return true;
}

/// Computes `NativeViewComponent::subtag` for a node carrying `nv.date_picker`:
///   bit 0 = `has_visual_children` (`0` = native date picker control, `1` = child-deferral container).
[[nodiscard]] inline uint16_t date_picker_subtag(const host::SceneReader& scene, uint32_t node_index) noexcept {
  return host::has_visual_children(scene, node_index) ? 1u : 0u;
}

/// Per-node snapshot cache for `nv.date_picker` fallback `PaintComponent` adapters (Windows D2D).
using DatePickerPaintState =
    host::ResolvedPaintState<DatePickerResolvedState, DatePickerEntry, resolve_date_picker_state>;

}  // namespace nv::date_picker
