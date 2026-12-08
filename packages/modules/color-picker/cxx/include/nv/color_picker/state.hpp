// Shared C++20 `nv.color_picker` state decoder, RGBA8888 payload codec, alpha masking,
// zero-allocation `#rrggbb` / `#rrggbbaa` hex formatter & parser, HSV hue nudge, generated
// light/dark policy accessors, `measure_leaf` helper, and swatch paint geometry for desktop native
// leaves (GTK4 `GtkColorDialogButton`, Qt Widgets `QPushButton` + `QColorDialog` / Quick
// `QQuickPaintedItem`, Windows Win32 swatch + `ChooseColorW` / Direct2D).
//
// Zero hand-copied constants: every default dimension and light/dark color comes directly from
// generated `nv_color_picker_policy.generated.h` (`COLOR_PICKER_POLICY`).
#pragma once

#include <nv/color_picker/nv_color_picker_policy.generated.h>
#include <nv/color_picker/nv_color_picker_tables.generated.h>

#include <nv/host/component_registry.hpp>
#include <nv/host/leaf_measure.hpp>
#include <nv/host/scene_nodes.hpp>
#include <nv/paint_helpers.hpp>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <optional>
#include <string>
#include <string_view>

namespace nv::color_picker {

/// Minimum node width in logical px required to paint the inline monospace hex readout.
inline constexpr float kHexLabelMinWidthPx = 100.0f;

[[nodiscard]] constexpr float policy_default_width_px() noexcept {
  return static_cast<float>(NV_COLOR_PICKER_DEFAULT_WIDTH_PX);
}
[[nodiscard]] constexpr float policy_default_height_px() noexcept {
  return static_cast<float>(NV_COLOR_PICKER_DEFAULT_HEIGHT_PX);
}
[[nodiscard]] constexpr float policy_corner_radius_px() noexcept {
  return static_cast<float>(NV_COLOR_PICKER_CORNER_RADIUS_PX);
}
[[nodiscard]] constexpr float policy_border_width_px() noexcept {
  return static_cast<float>(NV_COLOR_PICKER_BORDER_WIDTH_PX);
}
[[nodiscard]] constexpr float policy_checker_size_px() noexcept {
  return static_cast<float>(NV_COLOR_PICKER_CHECKER_SIZE_PX);
}
[[nodiscard]] constexpr float policy_disabled_alpha() noexcept {
  return static_cast<float>(NV_COLOR_PICKER_DISABLED_ALPHA_PCT) / 100.0f;
}
[[nodiscard]] inline host::Rgba policy_border_color(bool dark) noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_COLOR_PICKER_BORDER_RGBA[dark ? 1u : 0u])};
}
[[nodiscard]] inline host::Rgba policy_surface_color(bool dark) noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_COLOR_PICKER_SURFACE_RGBA[dark ? 1u : 0u])};
}
[[nodiscard]] inline host::Rgba policy_text_color(bool dark) noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_COLOR_PICKER_TEXT_RGBA[dark ? 1u : 0u])};
}
[[nodiscard]] inline host::Rgba policy_checker_light_color(bool dark) noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_COLOR_PICKER_CHECKER_LIGHT_RGBA[dark ? 1u : 0u])};
}
[[nodiscard]] inline host::Rgba policy_checker_dark_color(bool dark) noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_COLOR_PICKER_CHECKER_DARK_RGBA[dark ? 1u : 0u])};
}

/// Preserves alpha when `supports_alpha` is true, else forces alpha to `0xFF`.
[[nodiscard]] constexpr host::Rgba normalize_color_alpha(host::Rgba color, bool supports_alpha) noexcept {
  return supports_alpha ? color : host::rgba_color(color.r(), color.g(), color.b(), 0xFFu);
}

/// Encodes `color` into a packed RGBA8888 payload word (`r | g<<8 | b<<16 | a<<24`), masking alpha when `!supports_alpha`.
[[nodiscard]] constexpr uint32_t encode_color_payload(host::Rgba color, bool supports_alpha) noexcept {
  return normalize_color_alpha(color, supports_alpha).packed;
}

/// Decodes a packed RGBA8888 payload word back into `host::Rgba`.
[[nodiscard]] constexpr host::Rgba decode_color_payload(uint32_t word) noexcept { return host::Rgba{word}; }

namespace detail {

inline constexpr char kHexLower[16] = {'0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 'a', 'b', 'c', 'd', 'e', 'f'};

constexpr void write_hex_byte(uint8_t b, char* out) noexcept {
  out[0] = kHexLower[(b >> 4u) & 0x0Fu];
  out[1] = kHexLower[b & 0x0Fu];
}

[[nodiscard]] constexpr int parse_hex_nibble(char c) noexcept {
  if (c >= '0' && c <= '9') return c - '0';
  if (c >= 'a' && c <= 'f') return c - 'a' + 10;
  if (c >= 'A' && c <= 'F') return c - 'A' + 10;
  return -1;
}

[[nodiscard]] constexpr std::optional<uint8_t> parse_hex_byte(char hi, char lo) noexcept {
  const int h = parse_hex_nibble(hi);
  const int l = parse_hex_nibble(lo);
  if (h < 0 || l < 0) return std::nullopt;
  return static_cast<uint8_t>((h << 4) | l);
}

[[nodiscard]] constexpr bool is_ascii_space(char c) noexcept {
  return c == ' ' || c == '\t' || c == '\n' || c == '\r' || c == '\v' || c == '\f';
}

[[nodiscard]] inline float rem_euclid(float x, float m) noexcept {
  const float r = std::fmod(x, m);
  return r < 0.0f ? (r + m) : r;
}

}  // namespace detail

/// Formats `color` as lowercase `#rrggbb` into `buf` with zero heap allocations.
[[nodiscard]] inline std::string_view format_hex_rgb(host::Rgba color, char (&buf)[7]) noexcept {
  buf[0] = '#';
  detail::write_hex_byte(color.r(), buf + 1);
  detail::write_hex_byte(color.g(), buf + 3);
  detail::write_hex_byte(color.b(), buf + 5);
  return std::string_view(buf, 7u);
}

/// Formats `color` as lowercase `#rrggbbaa` into `buf` with zero heap allocations.
[[nodiscard]] inline std::string_view format_hex_rgba(host::Rgba color, char (&buf)[9]) noexcept {
  buf[0] = '#';
  detail::write_hex_byte(color.r(), buf + 1);
  detail::write_hex_byte(color.g(), buf + 3);
  detail::write_hex_byte(color.b(), buf + 5);
  detail::write_hex_byte(color.a(), buf + 7);
  return std::string_view(buf, 9u);
}

/// Formats `color` as `#rrggbbaa` when `supports_alpha && a < 255`, else `#rrggbb`.
[[nodiscard]] inline std::string format_hex_string(host::Rgba color, bool supports_alpha) {
  const host::Rgba norm = normalize_color_alpha(color, supports_alpha);
  if (supports_alpha && norm.a() < 255u) {
    char buf[9]{};
    return std::string(format_hex_rgba(norm, buf));
  }
  char buf[7]{};
  return std::string(format_hex_rgb(norm, buf));
}

/// Parses `#rgb`, `#rgba`, `#rrggbb`, or `#rrggbbaa` (case-insensitive, trimmed) with zero allocations.
[[nodiscard]] constexpr std::optional<host::Rgba> parse_hex_color(std::string_view raw) noexcept {
  size_t start = 0u;
  size_t end = raw.size();
  while (start < end && detail::is_ascii_space(raw[start])) ++start;
  while (end > start && detail::is_ascii_space(raw[end - 1u])) --end;
  const std::string_view s = raw.substr(start, end - start);
  if (s.empty() || s[0] != '#') return std::nullopt;
  const std::string_view hex = s.substr(1u);
  if (hex.size() == 3u) {
    const int r = detail::parse_hex_nibble(hex[0]);
    const int g = detail::parse_hex_nibble(hex[1]);
    const int b = detail::parse_hex_nibble(hex[2]);
    if (r < 0 || g < 0 || b < 0) return std::nullopt;
    return host::rgba_color(static_cast<uint8_t>(r * 17), static_cast<uint8_t>(g * 17),
                            static_cast<uint8_t>(b * 17), 0xFFu);
  }
  if (hex.size() == 4u) {
    const int r = detail::parse_hex_nibble(hex[0]);
    const int g = detail::parse_hex_nibble(hex[1]);
    const int b = detail::parse_hex_nibble(hex[2]);
    const int a = detail::parse_hex_nibble(hex[3]);
    if (r < 0 || g < 0 || b < 0 || a < 0) return std::nullopt;
    return host::rgba_color(static_cast<uint8_t>(r * 17), static_cast<uint8_t>(g * 17),
                            static_cast<uint8_t>(b * 17), static_cast<uint8_t>(a * 17));
  }
  if (hex.size() == 6u) {
    const auto r = detail::parse_hex_byte(hex[0], hex[1]);
    const auto g = detail::parse_hex_byte(hex[2], hex[3]);
    const auto b = detail::parse_hex_byte(hex[4], hex[5]);
    if (!r || !g || !b) return std::nullopt;
    return host::rgba_color(*r, *g, *b, 0xFFu);
  }
  if (hex.size() == 8u) {
    const auto r = detail::parse_hex_byte(hex[0], hex[1]);
    const auto g = detail::parse_hex_byte(hex[2], hex[3]);
    const auto b = detail::parse_hex_byte(hex[4], hex[5]);
    const auto a = detail::parse_hex_byte(hex[6], hex[7]);
    if (!r || !g || !b || !a) return std::nullopt;
    return host::rgba_color(*r, *g, *b, *a);
  }
  return std::nullopt;
}

/// Converts `(hue_deg, sat, val, alpha)` to `host::Rgba` (matches Rust `hsv_to_rgba`).
[[nodiscard]] inline host::Rgba hsv_to_rgba(float hue_deg, float sat, float val, uint8_t alpha) noexcept {
  const float h = detail::rem_euclid(std::isfinite(hue_deg) ? hue_deg : 0.0f, 360.0f);
  const float s = std::isfinite(sat) ? std::clamp(sat, 0.0f, 1.0f) : 0.0f;
  const float v = std::isfinite(val) ? std::clamp(val, 0.0f, 1.0f) : 0.0f;
  const float c = v * s;
  const float sector = h / 60.0f;
  const float x = c * (1.0f - std::fabs(std::fmod(sector, 2.0f) - 1.0f));
  const float m = v - c;
  float r1 = 0.0f, g1 = 0.0f, b1 = 0.0f;
  if (sector < 1.0f) {
    r1 = c;
    g1 = x;
  } else if (sector < 2.0f) {
    r1 = x;
    g1 = c;
  } else if (sector < 3.0f) {
    g1 = c;
    b1 = x;
  } else if (sector < 4.0f) {
    g1 = x;
    b1 = c;
  } else if (sector < 5.0f) {
    r1 = x;
    b1 = c;
  } else {
    r1 = c;
    b1 = x;
  }
  const auto to_u8 = [&](float f) noexcept {
    return static_cast<uint8_t>(std::lround(std::clamp(f + m, 0.0f, 1.0f) * 255.0f));
  };
  return host::rgba_color(to_u8(r1), to_u8(g1), to_u8(b1), alpha);
}

/// Shifts HSV hue by `delta_deg`, preserving saturation/value/alpha (matches Rust `nudge_color_hue`).
[[nodiscard]] inline host::Rgba nudge_color_hue(host::Rgba color, float delta_deg, bool supports_alpha) noexcept {
  const host::Rgba norm = normalize_color_alpha(color, supports_alpha);
  const float r = static_cast<float>(norm.r()) / 255.0f;
  const float g = static_cast<float>(norm.g()) / 255.0f;
  const float b = static_cast<float>(norm.b()) / 255.0f;
  const float max_c = std::max({r, g, b});
  const float min_c = std::min({r, g, b});
  const float diff = max_c - min_c;
  if (diff < 1e-4f) {
    return hsv_to_rgba(delta_deg >= 0.0f ? 215.0f : 340.0f, 0.78f, 0.90f, norm.a());
  }
  float hue = 0.0f;
  if (std::fabs(max_c - r) < 1e-6f) {
    hue = 60.0f * detail::rem_euclid((g - b) / diff, 6.0f);
  } else if (std::fabs(max_c - g) < 1e-6f) {
    hue = 60.0f * (((b - r) / diff) + 2.0f);
  } else {
    hue = 60.0f * (((r - g) / diff) + 4.0f);
  }
  return hsv_to_rgba(hue + delta_deg, diff / max_c, max_c, norm.a());
}

/// Intrinsic `nv/host/leaf_measure.hpp` helper matching Rust `ColorPickerMeasureHook`.
[[nodiscard]] inline bool measure_color_picker_leaf(const NvLeafMeasureInput& input, float& out_w,
                                                    float& out_h) noexcept {
  return host::leaf_measure_clamped_box(input, policy_default_width_px(), policy_default_height_px(),
                                        policy_default_width_px(), out_w, out_h);
}

/// Lightweight per-node paint snapshot for Qt Quick and Windows Direct2D painters.
struct ColorPickerEntry {
  host::Rgba value{0xFF000000u};
  bool supports_alpha = false;
  bool disabled = false;
  bool rtl = false;
  std::optional<host::Rgba> tint;
  host::ControlStyleOverrides style;
  bool defer_to_children = false;

  friend bool operator==(const ColorPickerEntry&, const ColorPickerEntry&) = default;
};

/// Resolved paint geometry for `nv.color_picker` (matches Skia `ColorPickerSkiaSystem`).
struct ColorPickerGeometry {
  float width = 0.0f;
  float height = 0.0f;
  float radius = 0.0f;
  float border_width = 1.0f;
  float disabled_layer_alpha = 1.0f;
  bool draw_surface = true;
  bool draw_border = true;
  host::Rgba surface_color{};
  host::Rgba border_color{};
  host::Rgba inner_border_color{};
  float swatch_x = 0.0f;
  float swatch_y = 0.0f;
  float swatch_w = 0.0f;
  float swatch_h = 0.0f;
  float swatch_radius = 0.0f;
  bool draw_checkerboard = false;
  float checker_size = 4.0f;
  host::Rgba checker_light{};
  host::Rgba checker_dark{};
  host::Rgba swatch_color{};
  bool show_hex = false;
  float text_left = 0.0f;
  float text_right = 0.0f;
  host::Rgba text_color{};
};

[[nodiscard]] inline std::optional<ColorPickerGeometry> compute_color_picker_geometry(const ColorPickerEntry& entry,
                                                                                      float w, float h) noexcept {
  if (entry.defer_to_children || !std::isfinite(w) || !std::isfinite(h) || w <= 0.0f || h <= 0.0f) {
    return std::nullopt;
  }
  const bool dark = entry.style.is_dark;
  const float raw_radius = entry.style.visual_border_radius.value_or(policy_corner_radius_px());
  const bool explicit_zero = entry.style.visual_border_radius.has_value() && *entry.style.visual_border_radius <= 0.0f;
  const float exp_bw = entry.style.visual_border_width.value_or(0.0f);
  const bool has_exp_border = entry.style.has_visual_border();
  const host::Rgba norm = normalize_color_alpha(entry.value, entry.supports_alpha);

  ColorPickerGeometry g{};
  g.width = w;
  g.height = h;
  g.radius = std::min({std::max(0.0f, raw_radius), w * 0.5f, h * 0.5f});
  g.disabled_layer_alpha =
      (entry.disabled && !entry.style.has_explicit_opacity) ? policy_disabled_alpha() : 1.0f;
  g.draw_surface = !entry.style.visual_background.has_value() && !entry.style.has_background_fill;
  g.draw_border = !has_exp_border;
  g.border_width = has_exp_border ? exp_bw : std::min({policy_border_width_px(), w * 0.25f, h * 0.25f});
  g.surface_color = policy_surface_color(dark);
  g.border_color = entry.tint.value_or(policy_border_color(dark));
  const host::Rgba base_border = policy_border_color(dark);
  g.inner_border_color = host::rgba_color(base_border.r(), base_border.g(), base_border.b(), 120u);

  g.show_hex = w >= kHexLabelMinWidthPx;
  const float pad = std::min({3.0f + g.border_width, w * 0.2f, h * 0.2f});
  const float inner_h = std::max(0.0f, h - pad * 2.0f);
  if (g.show_hex) {
    const float sw = std::min(std::clamp(inner_h, 16.0f, 32.0f), std::max(0.0f, w - pad * 2.0f));
    g.swatch_w = sw;
    g.swatch_h = sw;
    g.swatch_y = (h - sw) * 0.5f;
    g.swatch_x = entry.rtl ? (w - pad - sw) : pad;
  } else {
    g.swatch_x = pad;
    g.swatch_y = pad;
    g.swatch_w = std::max(0.0f, w - pad * 2.0f);
    g.swatch_h = inner_h;
  }
  g.swatch_radius =
      explicit_zero ? 0.0f : std::min({std::max(2.0f, g.radius - 2.0f), g.swatch_w * 0.5f, g.swatch_h * 0.5f});

  g.swatch_color = norm;
  g.draw_checkerboard = norm.a() < 255u;
  g.checker_size = std::max(2.0f, policy_checker_size_px());
  g.checker_light = policy_checker_light_color(dark);
  g.checker_dark = policy_checker_dark_color(dark);

  if (g.show_hex) {
    constexpr float kGap = 8.0f;
    if (entry.rtl) {
      g.text_left = pad;
      g.text_right = std::max(pad, g.swatch_x - kGap);
    } else {
      g.text_left = std::min(w - pad, g.swatch_x + g.swatch_w + kGap);
      g.text_right = std::max(g.text_left, w - pad);
    }
    g.text_color = entry.style.text_color.value_or(policy_text_color(dark));
  }
  return g;
}

/// Fully resolved state and style overrides for one `nv.color_picker` node.
struct ColorPickerResolvedState {
  host::Rgba value{0xFF000000u};
  bool supports_alpha = false;
  bool disabled = false;
  bool core_disabled = false;
  bool rtl = false;
  std::string label;
  std::optional<host::Rgba> tint;
  bool has_visual_children = false;
  host::ControlStyleOverrides style;

  [[nodiscard]] constexpr bool effective_disabled() const noexcept { return disabled || core_disabled; }
  [[nodiscard]] constexpr bool defer_to_children() const noexcept { return has_visual_children; }
  [[nodiscard]] constexpr host::Rgba normalized_value() const noexcept {
    return normalize_color_alpha(value, supports_alpha);
  }
  [[nodiscard]] std::string hex_string() const { return format_hex_string(value, supports_alpha); }

  [[nodiscard]] ColorPickerEntry to_paint_entry() const {
    return ColorPickerEntry{
        normalized_value(), supports_alpha, effective_disabled(), rtl, tint, style, has_visual_children,
    };
  }

  friend bool operator==(const ColorPickerResolvedState&, const ColorPickerResolvedState&) = default;
};

/// Resolves one `nv.color_picker` node's fields, normalized alpha, disabled state, style, and color scheme.
[[nodiscard]] inline bool resolve_color_picker_state(const host::SceneReader& scene, const host::SceneTables& tables,
                                                     const host::TableReader& cp_table, uint32_t node_index,
                                                     ColorPickerResolvedState& out) {
  const std::optional<uint32_t> row_idx = cp_table.row_of_node(node_index);
  if (!row_idx) return false;

  const host::RowRef r(&cp_table, *row_idx, &NV_TABLE_COLOR_PICKER_DESC);
  out = ColorPickerResolvedState{};
  out.supports_alpha = r.boolean(NV_TABLE_COLOR_PICKER_SUPPORTS_ALPHA);
  out.value = normalize_color_alpha(host::Rgba{r.bits(NV_TABLE_COLOR_PICKER_VALUE)}, out.supports_alpha);
  out.disabled = r.boolean(NV_TABLE_COLOR_PICKER_DISABLED);
  out.label.assign(r.str(NV_TABLE_COLOR_PICKER_LABEL, scene));
  out.tint = r.opt_color(NV_TABLE_COLOR_PICKER_TINT);
  out.rtl = scene.is_rtl(node_index);
  out.has_visual_children = host::has_visual_children(scene, node_index);
  out.core_disabled = host::is_subtree_disabled(scene, tables.interaction, node_index);
  host::read_control_style_overrides(scene, tables, node_index, out.style);
  return true;
}

/// Computes `NativeViewComponent::subtag` for a node carrying `nv.color_picker`:
///   bit 0 = `has_visual_children` (`0` = native color picker control, `1` = child-deferral container).
[[nodiscard]] inline uint16_t color_picker_subtag(const host::SceneReader& scene, uint32_t node_index) noexcept {
  return host::has_visual_children(scene, node_index) ? 1u : 0u;
}

/// Per-node snapshot cache for `nv.color_picker` `PaintComponent` adapters (Windows D2D).
using ColorPickerPaintState =
    host::ResolvedPaintState<ColorPickerResolvedState, ColorPickerEntry, resolve_color_picker_state>;

}  // namespace nv::color_picker
