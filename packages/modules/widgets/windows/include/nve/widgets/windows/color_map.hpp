// Windows Adaptive Cards 1.5 color, container style, spacing, and typography mapping.
//
// Enforces the exact cross-platform color precedence (`docs/design/widgets.md` §1.3 & §3.2 #3):
//   1. `nve.adaptive_paint` `SystemColor` (`!= NONE`) -> AC HostConfig token
//   2. `nve.adaptive_paint` `SemanticTone` (`bg_tone` / `fg_tone`, or custom Light/Dark pair)
//   3. Fixed `nve.typography.color` / `nve.visual.background` RGBA luminance/hue fallback
#pragma once

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <optional>
#include <string_view>

#include <nve/date_text/windows/adaptive_card.hpp>
#include <nve/generated/nve_tables.generated.h>
#include <nve/host/table_reader.hpp>

namespace nve::widgets_windows {

/// Resolved Adaptive Cards 1.5 `TextBlock` foreground styling.
struct ResolvedTextColor {
  /// AC 1.5 `TextBlock.color` enum (`""` = omit / inherit HostConfig default).
  std::string_view color{};
  bool is_subtle = false;
};

/// Maps a `SemanticTone` (`NVE_SEMANTIC_TONE_*`) to an AC 1.5 `Container.style` token.
[[nodiscard]] constexpr std::string_view map_semantic_tone_to_container_style(uint32_t tone) noexcept {
  switch (tone) {
    case NVE_SEMANTIC_TONE_EMPHASIS: return "emphasis";
    case NVE_SEMANTIC_TONE_ACCENT: return "accent";
    case NVE_SEMANTIC_TONE_GOOD: return "good";
    case NVE_SEMANTIC_TONE_WARNING: return "warning";
    case NVE_SEMANTIC_TONE_ATTENTION: return "attention";
    case NVE_SEMANTIC_TONE_DEFAULT:
    default: return "default";
  }
}

/// Maps a `SemanticTone` (`NVE_SEMANTIC_TONE_*`) to an AC 1.5 `TextBlock.color` + subtlety pair.
[[nodiscard]] constexpr ResolvedTextColor map_semantic_tone_to_text_color(uint32_t tone) noexcept {
  switch (tone) {
    case NVE_SEMANTIC_TONE_EMPHASIS: return {"default", true};
    case NVE_SEMANTIC_TONE_ACCENT: return {"accent", false};
    case NVE_SEMANTIC_TONE_GOOD: return {"good", false};
    case NVE_SEMANTIC_TONE_WARNING: return {"warning", false};
    case NVE_SEMANTIC_TONE_ATTENTION: return {"attention", false};
    case NVE_SEMANTIC_TONE_DEFAULT:
    default: return {"default", false};
  }
}

/// Maps a `SystemColor` (`NVE_SYSTEM_COLOR_*`) to an AC 1.5 `Container.style` token.
/// Returns empty when `system_color == NVE_SYSTEM_COLOR_NONE`.
[[nodiscard]] constexpr std::string_view map_system_color_to_container_style(uint32_t system_color) noexcept {
  switch (system_color) {
    case NVE_SYSTEM_COLOR_SURFACE_CANVAS:
    case NVE_SYSTEM_COLOR_SURFACE_BASE:
    case NVE_SYSTEM_COLOR_BORDER_SUBTLE:
    case NVE_SYSTEM_COLOR_BORDER_STRONG: return "default";
    case NVE_SYSTEM_COLOR_SURFACE_ELEVATED:
    case NVE_SYSTEM_COLOR_SURFACE_SUBTLE: return "emphasis";
    case NVE_SYSTEM_COLOR_ACCENT:
    case NVE_SYSTEM_COLOR_ACCENT_SUBTLE:
    case NVE_SYSTEM_COLOR_INFO: return "accent";
    case NVE_SYSTEM_COLOR_SUCCESS: return "good";
    case NVE_SYSTEM_COLOR_WARNING: return "warning";
    case NVE_SYSTEM_COLOR_DANGER: return "attention";
    case NVE_SYSTEM_COLOR_LABEL_PRIMARY:
    case NVE_SYSTEM_COLOR_LABEL_SECONDARY:
    case NVE_SYSTEM_COLOR_LABEL_TERTIARY:
    case NVE_SYSTEM_COLOR_ON_ACCENT: return "default";
    case NVE_SYSTEM_COLOR_NONE:
    default: return {};
  }
}

/// Maps a `SystemColor` (`NVE_SYSTEM_COLOR_*`) to an AC 1.5 `TextBlock.color` + `isSubtle`.
/// Returns `std::nullopt` when `system_color == NVE_SYSTEM_COLOR_NONE`.
[[nodiscard]] constexpr std::optional<ResolvedTextColor> map_system_color_to_text_color(
    uint32_t system_color) noexcept {
  switch (system_color) {
    case NVE_SYSTEM_COLOR_LABEL_PRIMARY: return ResolvedTextColor{"default", false};
    case NVE_SYSTEM_COLOR_LABEL_SECONDARY:
    case NVE_SYSTEM_COLOR_LABEL_TERTIARY: return ResolvedTextColor{"default", true};
    case NVE_SYSTEM_COLOR_ACCENT:
    case NVE_SYSTEM_COLOR_ACCENT_SUBTLE:
    case NVE_SYSTEM_COLOR_INFO: return ResolvedTextColor{"accent", false};
    // AC 1.5 `Container.style: "accent"` already sets a contrasting `default` foreground color
    // (dark on Windows 11's light-tinted accent surface); forcing `"light"` produces white-on-light.
    case NVE_SYSTEM_COLOR_ON_ACCENT: return ResolvedTextColor{"default", false};
    case NVE_SYSTEM_COLOR_SUCCESS: return ResolvedTextColor{"good", false};
    case NVE_SYSTEM_COLOR_WARNING: return ResolvedTextColor{"warning", false};
    case NVE_SYSTEM_COLOR_DANGER: return ResolvedTextColor{"attention", false};
    case NVE_SYSTEM_COLOR_SURFACE_CANVAS:
    case NVE_SYSTEM_COLOR_SURFACE_BASE:
    case NVE_SYSTEM_COLOR_SURFACE_ELEVATED:
    case NVE_SYSTEM_COLOR_SURFACE_SUBTLE:
    case NVE_SYSTEM_COLOR_BORDER_SUBTLE:
    case NVE_SYSTEM_COLOR_BORDER_STRONG: return ResolvedTextColor{"default", false};
    case NVE_SYSTEM_COLOR_NONE:
    default: return std::nullopt;
  }
}

/// Computes perceptual luminance (`0..255`, BT.709 integer approximation) of an RGBA8888 color.
[[nodiscard]] constexpr uint32_t rgba_luminance(host::Rgba c) noexcept {
  return (54u * static_cast<uint32_t>(c.r()) + 183u * static_cast<uint32_t>(c.g()) +
          19u * static_cast<uint32_t>(c.b())) >>
         8u;
}

/// Constant-time exact-RGBA lookup mirroring Rust `nve_widgets::match_stock_light_theme_rgba`.
[[nodiscard]] constexpr uint32_t match_stock_light_theme_rgba(host::Rgba c) noexcept {
  const uint32_t rrggbbaa = (static_cast<uint32_t>(c.r()) << 24u) | (static_cast<uint32_t>(c.g()) << 16u) |
                            (static_cast<uint32_t>(c.b()) << 8u) | static_cast<uint32_t>(c.a());
  switch (rrggbbaa) {
    case 0xFFFF'FFFFu: return NVE_SYSTEM_COLOR_SURFACE_BASE;
    case 0xF8FA'FCFFu:
    case 0xF9FA'FBFFu:
    case 0xF5F7'FAFFu: return NVE_SYSTEM_COLOR_SURFACE_CANVAS;
    case 0xF1F5'F9FFu:
    case 0xF3F4'F6FFu:
    case 0xF4F4'F5FFu: return NVE_SYSTEM_COLOR_SURFACE_SUBTLE;
    case 0x0F17'2AFFu:
    case 0x1118'27FFu:
    case 0x1818'1BFFu:
    case 0x0000'00FFu: return NVE_SYSTEM_COLOR_LABEL_PRIMARY;
    case 0x4755'69FFu:
    case 0x4B55'63FFu:
    case 0x5252'5BFFu: return NVE_SYSTEM_COLOR_LABEL_SECONDARY;
    case 0x6474'8BFFu:
    case 0x6B72'80FFu:
    case 0x7171'7AFFu: return NVE_SYSTEM_COLOR_LABEL_TERTIARY;
    case 0xE2E8'F0FFu:
    case 0xE5E7'EBFFu:
    case 0xE4E4'E7FFu: return NVE_SYSTEM_COLOR_BORDER_SUBTLE;
    case 0x94A3'B8FFu:
    case 0xCBD5'E1FFu:
    case 0xD1D5'DBFFu:
    case 0xD4D4'D8FFu: return NVE_SYSTEM_COLOR_BORDER_STRONG;
    case 0x2563'EBFFu:
    case 0x007A'FFFFu:
    case 0x3B82'F6FFu: return NVE_SYSTEM_COLOR_ACCENT;
    case 0xDBEA'FEFFu: return NVE_SYSTEM_COLOR_ACCENT_SUBTLE;
    case 0x16A3'4AFFu:
    case 0x22C5'5EFFu: return NVE_SYSTEM_COLOR_SUCCESS;
    case 0xD977'06FFu:
    case 0xF59E'0BFFu: return NVE_SYSTEM_COLOR_WARNING;
    case 0xDC26'26FFu:
    case 0xEF44'44FFu: return NVE_SYSTEM_COLOR_DANGER;
    case 0x0284'C7FFu:
    case 0x0EA5'E9FFu: return NVE_SYSTEM_COLOR_INFO;
    default: return NVE_SYSTEM_COLOR_NONE;
  }
}

/// Maps an explicit fixed RGBA foreground color to an AC 1.5 `TextBlock` color token using hue
/// dominance for chromatic accents and BT.709 luminance buckets for neutral grays (mapping dark
/// neutrals to adaptive `"default"` so text never turns black-on-black in Windows 11 Dark Mode).
[[nodiscard]] constexpr ResolvedTextColor fallback_text_color_from_rgba(host::Rgba c) noexcept {
  if (c.a() == 0u) return {"default", true};
  const uint8_t r = c.r();
  const uint8_t g = c.g();
  const uint8_t b = c.b();
  const uint8_t hi = std::max(r, std::max(g, b));
  const uint8_t lo = std::min(r, std::min(g, b));
  const uint8_t chroma = static_cast<uint8_t>(hi - lo);
  if (chroma >= 56u) {
    if (r >= 170u && g >= 110u && b < 95u && (r - b) >= 85u) return {"warning", false};
    if (r > g && r > b && (r - g) >= 48u && (r - b) >= 48u) return {"attention", false};
    if (g >= r && g > b && (g - r) >= 32u && (g - b) >= 32u) return {"good", false};
    if (b > r && b >= g && (b - r) >= 32u) return {"accent", false};
  }
  const uint32_t lum = rgba_luminance(c);
  if (lum >= 208u) return {"light", false};
  if (lum >= 96u) return {"default", true};
  return {"default", false};
}

/// Maps an explicit fixed RGBA background color (`a() > 0`) to an AC 1.5 `Container.style` token.
[[nodiscard]] constexpr std::string_view fallback_container_style_from_rgba(host::Rgba c) noexcept {
  if (c.a() == 0u) return {};
  const uint8_t r = c.r();
  const uint8_t g = c.g();
  const uint8_t b = c.b();
  const uint8_t hi = std::max(r, std::max(g, b));
  const uint8_t lo = std::min(r, std::min(g, b));
  const uint8_t chroma = static_cast<uint8_t>(hi - lo);
  if (chroma >= 48u) {
    if (r >= 170u && g >= 110u && b < 95u && (r - b) >= 75u) return "warning";
    if (r > g && r > b && (r - g) >= 40u && (r - b) >= 40u) return "attention";
    if (g >= r && g > b && (g - r) >= 28u && (g - b) >= 28u) return "good";
    if (b > r && b >= g && (b - r) >= 28u) return "accent";
  }
  const uint32_t lum = rgba_luminance(c);
  if (lum >= 246u || lum <= 18u) return "default";
  return "emphasis";
}

/// Resolves `TextBlock` color with exact precedence:
///   `accentable` -> `fg_system` -> `fg_tone` (or `has_dark_fg`) -> stock Light token -> RGBA fallback.
[[nodiscard]] constexpr ResolvedTextColor resolve_text_color(uint32_t fg_system, uint32_t fg_tone,
                                                             bool has_dark_fg,
                                                             std::optional<host::Rgba> explicit_rgba,
                                                             bool accentable,
                                                             bool has_adaptive_row = false) noexcept {
  if (accentable) return {"accent", false};
  if (const auto sys = map_system_color_to_text_color(fg_system); sys.has_value()) {
    return *sys;
  }
  if (fg_tone != NVE_SEMANTIC_TONE_DEFAULT || has_dark_fg) {
    return map_semantic_tone_to_text_color(fg_tone);
  }
  if (explicit_rgba.has_value()) {
    if (!has_adaptive_row) {
      const uint32_t stock = match_stock_light_theme_rgba(*explicit_rgba);
      if (stock != NVE_SYSTEM_COLOR_NONE && stock != NVE_SYSTEM_COLOR_SURFACE_BASE) {
        if (const auto mapped = map_system_color_to_text_color(stock); mapped.has_value()) {
          return *mapped;
        }
      }
    }
    return fallback_text_color_from_rgba(*explicit_rgba);
  }
  return {};
}

/// Resolves `Container.style` with exact precedence:
///   `accentable` -> `bg_system` -> `bg_tone` (or `has_dark_bg`) -> stock Light token -> fixed RGBA.
[[nodiscard]] constexpr std::string_view resolve_container_style(uint32_t bg_system, uint32_t bg_tone,
                                                                 bool has_dark_bg, host::Rgba background,
                                                                 bool accentable,
                                                                 bool has_adaptive_row = false) noexcept {
  if (accentable) return "accent";
  if (const std::string_view sys = map_system_color_to_container_style(bg_system); !sys.empty()) {
    return sys;
  }
  if (bg_tone != NVE_SEMANTIC_TONE_DEFAULT || has_dark_bg) {
    return map_semantic_tone_to_container_style(bg_tone);
  }
  if (!has_adaptive_row && background.a() > 0u) {
    const uint32_t stock = match_stock_light_theme_rgba(background);
    if (const std::string_view mapped = map_system_color_to_container_style(stock); !mapped.empty()) {
      return mapped;
    }
  }
  return fallback_container_style_from_rgba(background);
}

/// Maps `nve.layout` gap in points to an AC 1.5 `Spacing` enum token (`""` = default).
[[nodiscard]] inline std::string_view map_gap_to_spacing(float gap_px) noexcept {
  if (!std::isfinite(gap_px) || gap_px < 0.0f) return {};
  if (gap_px <= 0.5f) return "none";
  if (gap_px <= 4.0f) return "small";
  if (gap_px <= 8.0f) return "default";
  if (gap_px <= 16.0f) return "medium";
  if (gap_px <= 24.0f) return "large";
  return "extraLarge";
}

/// Maps `nve.typography.text_align` to an AC 1.5 `horizontalAlignment` token.
[[nodiscard]] constexpr std::string_view map_text_align(uint32_t align, bool is_rtl) noexcept {
  switch (align) {
    case NVE_TEXT_ALIGN_LEFT: return "left";
    case NVE_TEXT_ALIGN_RIGHT: return "right";
    case NVE_TEXT_ALIGN_CENTER: return "center";
    case NVE_TEXT_ALIGN_END: return is_rtl ? "left" : "right";
    case NVE_TEXT_ALIGN_START: return is_rtl ? "right" : std::string_view{};
    case NVE_TEXT_ALIGN_JUSTIFY:
    default: return {};
  }
}

/// Re-exports Slice 5A's deterministic px -> AC 1.5 `TextBlock.size` bucket mapper.
[[nodiscard]] inline std::string_view map_font_size(float px) noexcept {
  return date_text::windows::map_font_size_bucket(px);
}

/// Re-exports Slice 5A's deterministic CSS weight -> AC 1.5 `TextBlock.weight` bucket mapper.
[[nodiscard]] constexpr std::string_view map_font_weight(uint16_t weight) noexcept {
  return date_text::windows::map_font_weight_bucket(weight);
}

}  // namespace nve::widgets_windows
