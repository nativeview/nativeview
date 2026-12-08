// Shared C++20 `nv.time_picker` state decoder, wall-clock seconds math (`0..=86399`, `-1` unset),
// zero-allocation ISO/12h/24h formatter & parser, generated light/dark policy accessors,
// `measure_time_picker_leaf`, and fallback trigger geometry for desktop native leaves (GTK4,
// Qt Widgets `QTimeEdit` / Quick `QQuickPaintedItem`, Windows Win32 `DATETIMEPICK_CLASSW` / D2D).
//
// Zero hand-copied constants: every default dimension and light/dark color comes directly from
// generated `nv_time_picker_policy.generated.h` (`TIME_PICKER_POLICY`).
#pragma once

#include <nv/time_picker/nv_time_picker_policy.generated.h>
#include <nv/time_picker/nv_time_picker_tables.generated.h>

#include <nv/host/component_registry.hpp>
#include <nv/host/leaf_measure.hpp>
#include <nv/host/scene_nodes.hpp>
#include <nv/paint_helpers.hpp>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <limits>
#include <optional>
#include <string>
#include <string_view>
#include <utility>

namespace nv::time_picker {

/// Sentinel value indicating no time is selected (`-1`).
inline constexpr int32_t kTimeNone = -1;
/// Maximum valid wall-clock time in seconds since midnight (`23:59:59` = `86_399`).
inline constexpr int32_t kMaxTimeSeconds = 86399;
/// Default step interval in seconds (`60` = 1 minute).
inline constexpr uint32_t kDefaultStepSeconds = 60u;
/// Inline payload word representing `kTimeNone` (`UINT32_MAX`, keeping `0` valid for `00:00:00`).
inline constexpr uint32_t kTimePayloadNone = std::numeric_limits<uint32_t>::max();

[[nodiscard]] constexpr float policy_default_width_px() noexcept {
  return static_cast<float>(NV_TIME_PICKER_DEFAULT_WIDTH_PX);
}
[[nodiscard]] constexpr float policy_default_height_px() noexcept {
  return static_cast<float>(NV_TIME_PICKER_DEFAULT_HEIGHT_PX);
}
[[nodiscard]] constexpr float policy_min_width_px() noexcept {
  return static_cast<float>(NV_TIME_PICKER_MIN_WIDTH_PX);
}
[[nodiscard]] constexpr float policy_corner_radius_px() noexcept {
  return static_cast<float>(NV_TIME_PICKER_CORNER_RADIUS_PX);
}
[[nodiscard]] constexpr float policy_border_width_px() noexcept {
  return static_cast<float>(NV_TIME_PICKER_BORDER_WIDTH_PX);
}
[[nodiscard]] constexpr float policy_padding_x_px() noexcept {
  return static_cast<float>(NV_TIME_PICKER_PADDING_X_PX);
}
[[nodiscard]] constexpr float policy_icon_size_px() noexcept {
  return static_cast<float>(NV_TIME_PICKER_ICON_SIZE_PX);
}
[[nodiscard]] constexpr float policy_disabled_alpha() noexcept {
  return static_cast<float>(NV_TIME_PICKER_DISABLED_ALPHA_PCT) / 100.0f;
}
[[nodiscard]] inline host::Rgba policy_surface_color(bool dark) noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_TIME_PICKER_SURFACE_RGBA[dark ? 1u : 0u])};
}
[[nodiscard]] inline host::Rgba policy_border_color(bool dark) noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_TIME_PICKER_BORDER_RGBA[dark ? 1u : 0u])};
}
[[nodiscard]] inline host::Rgba policy_text_color(bool dark) noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_TIME_PICKER_TEXT_RGBA[dark ? 1u : 0u])};
}
[[nodiscard]] inline host::Rgba policy_placeholder_color(bool dark) noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_TIME_PICKER_PLACEHOLDER_RGBA[dark ? 1u : 0u])};
}
[[nodiscard]] inline host::Rgba policy_icon_color(bool dark) noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_TIME_PICKER_ICON_RGBA[dark ? 1u : 0u])};
}
[[nodiscard]] inline host::Rgba policy_tint_color(bool dark) noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_TIME_PICKER_TINT_RGBA[dark ? 1u : 0u])};
}

/// Resolves effective dark color scheme by walking `Visual::color_scheme` ancestors.
[[nodiscard]] inline bool resolve_effective_is_dark(const host::SceneReader& scene, const host::SceneTables& tables,
                                                    uint32_t node_index, bool default_dark = false) noexcept {
  return host::resolve_effective_is_dark(scene, tables.visual, node_index, default_dark);
}

/// Intrinsic `nv/host/leaf_measure.hpp` helper matching Rust `TimePickerMeasureHook`.
[[nodiscard]] inline bool measure_time_picker_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h,
                                                   float default_w = policy_default_width_px(),
                                                   float default_h = policy_default_height_px(),
                                                   float min_w = policy_min_width_px()) noexcept {
  if (host::leaf_has_visual_children(input)) return false;
  return host::leaf_measure_clamped_box(input, default_w, default_h, min_w, out_w, out_h);
}

/// Unpacked wall-clock time `(hour, minute, second)`.
struct WallTime {
  uint8_t hour = 0u;
  uint8_t minute = 0u;
  uint8_t second = 0u;

  friend constexpr bool operator==(const WallTime&, const WallTime&) noexcept = default;
};

/// Normalizes `step_seconds`, replacing `0` with `kDefaultStepSeconds` (`60`).
[[nodiscard]] constexpr uint32_t normalize_step_seconds(uint32_t step_seconds) noexcept {
  return step_seconds == 0u ? kDefaultStepSeconds : step_seconds;
}

/// Returns `true` when `step_seconds` implies seconds-level granularity (`normalized % 60 != 0`).
[[nodiscard]] constexpr bool shows_seconds(uint32_t step_seconds) noexcept {
  return (normalize_step_seconds(step_seconds) % 60u) != 0u;
}

/// Packs `(hour, minute, second)` into seconds since midnight (`0..=86_399`).
[[nodiscard]] constexpr std::optional<int32_t> pack_time(uint8_t hour, uint8_t minute, uint8_t second) noexcept {
  if (hour >= 24u || minute >= 60u || second >= 60u) return std::nullopt;
  return static_cast<int32_t>(hour) * 3600 + static_cast<int32_t>(minute) * 60 + static_cast<int32_t>(second);
}

/// Unpacks seconds since midnight (`0..=86_399`) into `WallTime`, rejecting `kTimeNone` and out-of-range values.
[[nodiscard]] constexpr std::optional<WallTime> unpack_time(int32_t secs) noexcept {
  if (secs < 0 || secs > kMaxTimeSeconds) return std::nullopt;
  const auto hour = static_cast<uint8_t>(secs / 3600);
  const auto minute = static_cast<uint8_t>((secs % 3600) / 60);
  const auto second = static_cast<uint8_t>(secs % 60);
  return WallTime{hour, minute, second};
}

/// Normalizes `(min, max)` into valid ordered bounds `(lo, hi)`, replacing invalid inputs with `kTimeNone`.
[[nodiscard]] constexpr std::pair<int32_t, int32_t> normalize_time_bounds(int32_t min, int32_t max) noexcept {
  const int32_t lo = unpack_time(min).has_value() ? min : kTimeNone;
  const int32_t hi = unpack_time(max).has_value() ? max : kTimeNone;
  if (lo != kTimeNone && hi != kTimeNone && lo > hi) return {hi, lo};
  return {lo, hi};
}

/// Clamps `secs` to normalized `[min, max]` bounds, returning `kTimeNone` when unset or invalid.
[[nodiscard]] constexpr int32_t clamp_time(int32_t secs, int32_t min, int32_t max) noexcept {
  if (!unpack_time(secs).has_value()) return kTimeNone;
  const auto [lo, hi] = normalize_time_bounds(min, max);
  int32_t out = secs;
  if (lo != kTimeNone && out < lo) out = lo;
  if (hi != kTimeNone && out > hi) out = hi;
  return out;
}

/// Steps `current` by `delta_steps * normalize_step_seconds(step_seconds)` clamped to `[min, max]`.
/// Matches Rust `step_time_seconds` exactly.
[[nodiscard]] constexpr std::optional<int32_t> step_time_seconds(int32_t current, int32_t min, int32_t max,
                                                                 uint32_t step_seconds, int32_t delta_steps) noexcept {
  if (delta_steps == 0) return std::nullopt;
  const auto [lo, hi] = normalize_time_bounds(min, max);
  const int32_t eff_lo = lo != kTimeNone ? lo : 0;
  const int32_t eff_hi = hi != kTimeNone ? hi : kMaxTimeSeconds;
  if (!unpack_time(current).has_value()) {
    const int32_t seed = (lo != kTimeNone) ? lo : ((hi != kTimeNone) ? hi : 0);
    return clamp_time(seed, lo, hi);
  }
  const int64_t step = static_cast<int64_t>(normalize_step_seconds(step_seconds));
  const int64_t base = static_cast<int64_t>(clamp_time(current, lo, hi));
  const int64_t raw = base + static_cast<int64_t>(delta_steps) * step;
  const int32_t clamped = (raw < static_cast<int64_t>(eff_lo))
                              ? eff_lo
                              : ((raw > static_cast<int64_t>(eff_hi)) ? eff_hi : static_cast<int32_t>(raw));
  return clamped == current ? std::nullopt : std::optional<int32_t>(clamped);
}

/// Formats valid seconds since midnight into `buf` as ISO-8601 `"HH:MM"` or `"HH:MM:SS"` with zero allocations.
[[nodiscard]] inline std::optional<std::string_view> format_iso_time(int32_t secs, bool include_seconds,
                                                                     char (&buf)[8]) noexcept {
  const auto wt = unpack_time(secs);
  if (!wt) return std::nullopt;
  buf[0] = static_cast<char>('0' + (wt->hour / 10u));
  buf[1] = static_cast<char>('0' + (wt->hour % 10u));
  buf[2] = ':';
  buf[3] = static_cast<char>('0' + (wt->minute / 10u));
  buf[4] = static_cast<char>('0' + (wt->minute % 10u));
  size_t len = 5u;
  if (include_seconds) {
    buf[5] = ':';
    buf[6] = static_cast<char>('0' + (wt->second / 10u));
    buf[7] = static_cast<char>('0' + (wt->second % 10u));
    len = 8u;
  }
  return std::string_view(buf, len);
}

/// Formats valid seconds since midnight as an owned ISO `"HH:MM"` / `"HH:MM:SS"` string (empty when unset/invalid).
[[nodiscard]] inline std::string format_iso_time_string(int32_t secs, bool include_seconds) {
  char buf[8]{};
  if (const auto s = format_iso_time(secs, include_seconds, buf)) return std::string(*s);
  return {};
}

/// Formats valid seconds since midnight for display into `buf` in 24h (`"HH:MM"` / `"HH:MM:SS"`)
/// or 12h (`"H:MM AM"` / `"HH:MM:SS PM"`) form with zero allocations.
[[nodiscard]] inline std::optional<std::string_view> format_display_time(int32_t secs, bool use_24h,
                                                                         bool include_seconds,
                                                                         char (&buf)[11]) noexcept {
  const auto wt = unpack_time(secs);
  if (!wt) return std::nullopt;
  size_t len = 0u;
  if (use_24h) {
    buf[len++] = static_cast<char>('0' + (wt->hour / 10u));
    buf[len++] = static_cast<char>('0' + (wt->hour % 10u));
  } else {
    const uint8_t rem = static_cast<uint8_t>(wt->hour % 12u);
    const uint8_t h12 = rem == 0u ? 12u : rem;
    if (h12 >= 10u) buf[len++] = static_cast<char>('0' + (h12 / 10u));
    buf[len++] = static_cast<char>('0' + (h12 % 10u));
  }
  buf[len++] = ':';
  buf[len++] = static_cast<char>('0' + (wt->minute / 10u));
  buf[len++] = static_cast<char>('0' + (wt->minute % 10u));
  if (include_seconds) {
    buf[len++] = ':';
    buf[len++] = static_cast<char>('0' + (wt->second / 10u));
    buf[len++] = static_cast<char>('0' + (wt->second % 10u));
  }
  if (!use_24h) {
    buf[len++] = ' ';
    buf[len++] = wt->hour >= 12u ? 'P' : 'A';
    buf[len++] = 'M';
  }
  return std::string_view(buf, len);
}

/// Formats valid seconds since midnight as an owned display string (empty when unset/invalid).
[[nodiscard]] inline std::string format_display_time_string(int32_t secs, bool use_24h, bool include_seconds) {
  char buf[11]{};
  if (const auto s = format_display_time(secs, use_24h, include_seconds, buf)) return std::string(*s);
  return {};
}

/// Strictly parses ISO-8601 `"HH:MM"` or `"HH:MM:SS"` into seconds since midnight (`0..=86_399`).
[[nodiscard]] constexpr std::optional<int32_t> parse_iso_time(std::string_view s) noexcept {
  if ((s.size() != 5u && s.size() != 8u) || s[2] != ':') return std::nullopt;
  const auto digit = [&](size_t idx) noexcept -> int32_t {
    const char c = s[idx];
    return (c >= '0' && c <= '9') ? static_cast<int32_t>(c - '0') : -1;
  };
  const int32_t h0 = digit(0), h1 = digit(1);
  const int32_t m0 = digit(3), m1 = digit(4);
  if (h0 < 0 || h1 < 0 || m0 < 0 || m1 < 0) return std::nullopt;
  int32_t sec = 0;
  if (s.size() == 8u) {
    if (s[5] != ':') return std::nullopt;
    const int32_t s0 = digit(6), s1 = digit(7);
    if (s0 < 0 || s1 < 0) return std::nullopt;
    sec = s0 * 10 + s1;
  }
  return pack_time(static_cast<uint8_t>(h0 * 10 + h1), static_cast<uint8_t>(m0 * 10 + m1), static_cast<uint8_t>(sec));
}

/// Parses ISO `"HH:MM[:SS]"` or 12-hour `"H:MM[:SS] AM/PM"` strings (case-insensitive AM/PM, trimmed).
[[nodiscard]] constexpr std::optional<int32_t> parse_time_input(std::string_view raw) noexcept {
  size_t b = 0u;
  size_t e = raw.size();
  while (b < e && (raw[b] == ' ' || raw[b] == '\t')) ++b;
  while (e > b && (raw[e - 1u] == ' ' || raw[e - 1u] == '\t')) --e;
  const std::string_view s = raw.substr(b, e - b);
  if (const auto iso = parse_iso_time(s)) return iso;
  // Try 12-hour form: "<1-2 digits>:<2 digits>[:<2 digits>] <AM|PM>"
  if (s.size() < 7u || s.size() > 11u) return std::nullopt;
  const char m1 = s[s.size() - 1u];
  const char m0 = s[s.size() - 2u];
  if ((m1 != 'M' && m1 != 'm') || s[s.size() - 3u] != ' ') return std::nullopt;
  bool is_pm = false;
  if (m0 == 'P' || m0 == 'p') {
    is_pm = true;
  } else if (m0 != 'A' && m0 != 'a') {
    return std::nullopt;
  }
  const std::string_view core = s.substr(0u, s.size() - 3u);
  const size_t colon1 = core.find(':');
  if (colon1 != 1u && colon1 != 2u) return std::nullopt;
  const auto digit = [](char c) noexcept -> int32_t {
    return (c >= '0' && c <= '9') ? static_cast<int32_t>(c - '0') : -1;
  };
  int32_t h12 = 0;
  for (size_t i = 0u; i < colon1; ++i) {
    const int32_t d = digit(core[i]);
    if (d < 0) return std::nullopt;
    h12 = h12 * 10 + d;
  }
  if (h12 < 1 || h12 > 12) return std::nullopt;
  const std::string_view rest = core.substr(colon1 + 1u);
  if (rest.size() != 2u && rest.size() != 5u) return std::nullopt;
  const int32_t min0 = digit(rest[0]), min1 = digit(rest[1]);
  if (min0 < 0 || min1 < 0) return std::nullopt;
  int32_t sec = 0;
  if (rest.size() == 5u) {
    if (rest[2] != ':') return std::nullopt;
    const int32_t s0 = digit(rest[3]), s1 = digit(rest[4]);
    if (s0 < 0 || s1 < 0) return std::nullopt;
    sec = s0 * 10 + s1;
  }
  const uint8_t hour24 = static_cast<uint8_t>((h12 % 12) + (is_pm ? 12 : 0));
  return pack_time(hour24, static_cast<uint8_t>(min0 * 10 + min1), static_cast<uint8_t>(sec));
}

/// Encodes seconds since midnight into `payload[0]` (`0..=86_399`, or `kTimePayloadNone` for unset/invalid).
[[nodiscard]] constexpr uint32_t encode_time_payload(int32_t secs) noexcept {
  return unpack_time(secs).has_value() ? static_cast<uint32_t>(secs) : kTimePayloadNone;
}

/// Decodes `payload[0]` into `kTimeNone`, valid `0..=86_399`, or `nullopt` if corrupt.
[[nodiscard]] constexpr std::optional<int32_t> decode_time_payload(uint32_t word) noexcept {
  if (word == kTimePayloadNone) return kTimeNone;
  if (word <= static_cast<uint32_t>(kMaxTimeSeconds)) return static_cast<int32_t>(word);
  return std::nullopt;
}

/// Lightweight per-node paint snapshot for Qt Quick and Windows Direct2D painters.
struct TimePickerEntry {
  int32_t value = kTimeNone;
  uint32_t step_seconds = kDefaultStepSeconds;
  bool use_24h = false;
  bool disabled = false;
  bool rtl = false;
  std::string placeholder;
  std::optional<host::Rgba> tint;
  host::ControlStyleOverrides style;
  bool defer_to_children = false;

  friend bool operator==(const TimePickerEntry&, const TimePickerEntry&) = default;
};

/// Resolved fallback trigger geometry for `nv.time_picker` (box + RTL-mirrored vector clock glyph).
struct TimePickerGeometry {
  host::TriggerBoxLayout box;
  bool draw_icon = false;
  float clock_cx = 0.0f;
  float clock_cy = 0.0f;
  float clock_radius = 0.0f;
  float clock_ring_radius = 0.0f;
  float clock_stroke_w = 1.0f;
  float min_hand_x = 0.0f;
  float min_hand_y = 0.0f;
  float hour_hand_x = 0.0f;
  float hour_hand_y = 0.0f;
};

[[nodiscard]] inline std::optional<TimePickerGeometry> compute_time_picker_geometry(const TimePickerEntry& entry,
                                                                                    float w, float h) noexcept {
  const bool dark = entry.style.is_dark;
  const bool is_placeholder = !unpack_time(entry.value).has_value();
  const auto box = host::compute_trigger_box_layout(
      w, h, entry.defer_to_children, entry.disabled, entry.rtl, is_placeholder, entry.tint, entry.style,
      policy_corner_radius_px(), policy_padding_x_px(), policy_icon_size_px(), 0.6f, policy_surface_color(dark),
      policy_border_color(dark), policy_text_color(dark), policy_placeholder_color(dark), policy_disabled_alpha());
  if (!box) return std::nullopt;

  TimePickerGeometry g{};
  g.box = *box;
  g.box.border_width = std::min({policy_border_width_px(), w * 0.25f, h * 0.25f});
  g.box.icon_color = entry.tint.value_or(policy_icon_color(dark));
  if (g.box.icon_size >= 6.0f) {
    const float sz = g.box.icon_size;
    g.draw_icon = true;
    g.clock_cx = g.box.icon_cx;
    g.clock_cy = g.box.icon_cy;
    g.clock_radius = std::max(sz * 0.5f, 2.0f);
    g.clock_stroke_w = std::clamp(sz * 0.095f, 1.0f, 2.0f);
    g.clock_ring_radius = std::max(g.clock_radius - g.clock_stroke_w * 0.5f, 1.0f);
    g.min_hand_x = g.clock_cx;
    g.min_hand_y = g.clock_cy - g.clock_radius * 0.52f;
    g.hour_hand_x = g.clock_cx + g.clock_radius * 0.36f;
    g.hour_hand_y = g.clock_cy;
  }
  return g;
}

/// Fully resolved state and style overrides for one `nv.time_picker` node.
struct TimePickerResolvedState {
  int32_t value = kTimeNone;
  int32_t min = kTimeNone;
  int32_t max = kTimeNone;
  uint32_t step_seconds = kDefaultStepSeconds;
  bool use_24h = false;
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
  [[nodiscard]] constexpr uint32_t normalized_step_seconds() const noexcept {
    return normalize_step_seconds(step_seconds);
  }
  [[nodiscard]] constexpr bool include_seconds() const noexcept { return shows_seconds(step_seconds); }
  [[nodiscard]] constexpr std::pair<int32_t, int32_t> normalized_bounds() const noexcept {
    return normalize_time_bounds(min, max);
  }
  [[nodiscard]] constexpr int32_t clamped_value() const noexcept { return clamp_time(value, min, max); }

  /// Returns `(text, is_placeholder)` using stack `disp_buf` for zero-alloc formatting.
  [[nodiscard]] std::pair<std::string_view, bool> display_text(char (&disp_buf)[11]) const noexcept {
    if (const auto s = format_display_time(clamped_value(), use_24h, include_seconds(), disp_buf)) {
      return {*s, false};
    }
    return {placeholder, true};
  }

  [[nodiscard]] TimePickerEntry to_paint_entry() const {
    return TimePickerEntry{
        clamped_value(),
        normalized_step_seconds(),
        use_24h,
        effective_disabled(),
        rtl,
        placeholder,
        tint,
        style,
        has_visual_children,
    };
  }

  friend bool operator==(const TimePickerResolvedState&, const TimePickerResolvedState&) = default;
};

/// Resolves one `nv.time_picker` node's fields, normalized bounds, ancestor disabled state,
/// `Visual`/`Typography` overrides, color scheme, and `has_visual_children` deferral flag into `out`.
[[nodiscard]] inline bool resolve_time_picker_state(const host::SceneReader& scene, const host::SceneTables& tables,
                                                    const host::TableReader& tp_table, uint32_t node_index,
                                                    TimePickerResolvedState& out) {
  const std::optional<uint32_t> row_idx = tp_table.row_of_node(node_index);
  if (!row_idx) return false;

  const host::RowRef r(&tp_table, *row_idx, &NV_TABLE_TIME_PICKER_DESC);
  out = TimePickerResolvedState{};
  const auto [lo, hi] = normalize_time_bounds(r.i32(NV_TABLE_TIME_PICKER_MIN), r.i32(NV_TABLE_TIME_PICKER_MAX));
  out.min = lo;
  out.max = hi;
  out.value = clamp_time(r.i32(NV_TABLE_TIME_PICKER_VALUE), lo, hi);
  out.step_seconds = normalize_step_seconds(r.bits(NV_TABLE_TIME_PICKER_STEP_SECONDS));
  out.use_24h = r.boolean(NV_TABLE_TIME_PICKER_USE_24H);
  out.disabled = r.boolean(NV_TABLE_TIME_PICKER_DISABLED);
  out.placeholder.assign(r.str(NV_TABLE_TIME_PICKER_PLACEHOLDER, scene));
  out.label.assign(r.str(NV_TABLE_TIME_PICKER_LABEL, scene));
  out.tint = r.opt_color(NV_TABLE_TIME_PICKER_TINT);
  out.rtl = scene.is_rtl(node_index);
  out.has_visual_children = host::has_visual_children(scene, node_index);
  out.core_disabled = host::is_subtree_disabled(scene, tables.interaction, node_index);
  host::read_control_style_overrides(scene, tables, node_index, out.style);
  return true;
}

/// Computes `NativeViewComponent::subtag` for a node carrying `nv.time_picker`:
///   bit 0 = `has_visual_children` (`0` = native time picker control, `1` = child-deferral container).
[[nodiscard]] inline uint16_t time_picker_subtag(const host::SceneReader& scene, uint32_t node_index) noexcept {
  return host::has_visual_children(scene, node_index) ? 1u : 0u;
}

/// Per-node snapshot cache for `nv.time_picker` fallback `PaintComponent` adapters (Windows D2D).
using TimePickerPaintState =
    host::ResolvedPaintState<TimePickerResolvedState, TimePickerEntry, resolve_time_picker_state>;

}  // namespace nv::time_picker
