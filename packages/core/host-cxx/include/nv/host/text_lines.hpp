// NV host runtime: where a host draws the lines of `text-decoration` itself.
#pragma once

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <vector>

#include "../generated/nv_runtime_abi.generated.h"
#include "../generated/nv_tables.generated.h"

namespace nv::host {

/// The lines of one run of text. Values that `set` (`NV_TEXT_DECORATION_SET_*`) leaves out follow
/// the color of the text and the size of the font.
struct TextLines {
  uint8_t lines = 0u;
  uint8_t style = NV_TEXT_DECORATION_STYLE_SOLID;
  uint8_t set = 0u;
  /// Color of the lines: their own, else that of the text.
  uint32_t rgba = 0xFF000000u;
  float thickness = 0.0f;  // points
  float offset = 0.0f;     // points from the baseline down to the upper edge of the underline
  float font_size = 16.0f;

  [[nodiscard]] static TextLines of(const NvTextRun& r) noexcept {
    const bool colored = (r.text_decoration_set & NV_TEXT_DECORATION_SET_COLOR) != 0u;
    return TextLines{r.text_decoration, r.text_decoration_style, r.text_decoration_set,
                     colored ? r.text_decoration_color : r.color, r.text_decoration_thickness,
                     r.text_underline_offset, r.font_size};
  }
  /// The bits of `lines` that carry a custom override: color or thickness applies to every line,
  /// while an underline offset applies only to `NV_TEXT_DECORATION_UNDERLINE`.
  [[nodiscard]] uint8_t custom_lines() const noexcept {
    if (lines == 0u) return 0u;
    if ((set & (NV_TEXT_DECORATION_SET_COLOR | NV_TEXT_DECORATION_SET_THICKNESS)) != 0u) return lines;
    return (set & NV_TEXT_DECORATION_SET_OFFSET) != 0u ? static_cast<uint8_t>(lines & NV_TEXT_DECORATION_UNDERLINE)
                                                       : uint8_t{0};
  }
  /// True when any bit of `lines` needs custom drawing (`custom_lines() != 0`).
  [[nodiscard]] bool own() const noexcept { return custom_lines() != 0u; }
  /// Upper bound of how far the lines reach from the baseline, past the box of the text included.
  [[nodiscard]] float reach() const noexcept {
    const float thick = (set & NV_TEXT_DECORATION_SET_THICKNESS) != 0u ? thickness : font_size / 14.0f;
    const float off = (set & NV_TEXT_DECORATION_SET_OFFSET) != 0u ? std::fabs(offset) : font_size / 9.0f;
    return off + 3.0f * std::max(1.0f, thick) + 3.0f + font_size;
  }

  friend bool operator==(const TextLines&, const TextLines&) noexcept = default;
};

/// Underlines and overlines lie behind the glyphs, a strike-through over them.
inline constexpr uint8_t kLinesBehindText = NV_TEXT_DECORATION_UNDERLINE | NV_TEXT_DECORATION_OVERLINE;

/// One line, in the units of `TextLines`, measured down from the baseline.
struct TextLineStroke {
  float center = 0.0f;
  float thickness = 1.0f;
  float pitch = 0.0f;  // between the two lines of a double one
  float wave_half = 3.0f, wave_amplitude = 1.5f;
};

/// Places `line` (one `NV_TEXT_DECORATION_*` bit). `top`: upper edge of the line of text, measured
/// down from the baseline (below zero). `pixel`: size of one device pixel.
[[nodiscard]] inline TextLineStroke place_text_line(const TextLines& t, uint8_t line, float top, float pixel) noexcept {
  const bool thick = (t.set & NV_TEXT_DECORATION_SET_THICKNESS) != 0u;
  // The proportions Skia and Android take for a font without metrics of its own.
  const float automatic = std::max(pixel, t.font_size / 18.0f);
  TextLineStroke s;
  s.thickness = thick ? std::max(pixel, t.thickness) : automatic;
  s.pitch = thick ? s.thickness + 1.0f : std::max(1.5f, s.thickness * 1.4f);
  s.wave_amplitude = std::max(1.5f, s.thickness * 1.25f);
  s.wave_half = std::max(3.0f, s.thickness * 2.5f);
  const float half = s.thickness * 0.5f + (t.style == NV_TEXT_DECORATION_STYLE_DOUBLE ? s.pitch * 0.5f
                                           : t.style == NV_TEXT_DECORATION_STYLE_WAVY ? s.wave_amplitude * 0.5f : 0.0f);
  if (line == NV_TEXT_DECORATION_UNDERLINE) {
    s.center = half + ((t.set & NV_TEXT_DECORATION_SET_OFFSET) != 0u ? t.offset : t.font_size / 9.0f);
  } else if (line == NV_TEXT_DECORATION_OVERLINE) {
    s.center = top + automatic - half;  // a thicker overline grows away from the text
  } else {
    s.center = automatic * 0.5f - t.font_size * 6.0f / 21.0f;
  }
  return s;
}

/// Calls `rule(y, stroke)` for each straight, dashed or wavy rule of `t`, `y` down from the baseline.
template <typename Rule>
void for_each_text_rule(const TextLines& t, float top, float pixel, Rule&& rule) {
  for (const uint8_t line : {uint8_t{NV_TEXT_DECORATION_UNDERLINE}, uint8_t{NV_TEXT_DECORATION_OVERLINE},
                             uint8_t{NV_TEXT_DECORATION_LINE_THROUGH}}) {
    if ((t.lines & line) == 0u) continue;
    const TextLineStroke s = place_text_line(t, line, top, pixel);
    if (t.style == NV_TEXT_DECORATION_STYLE_DOUBLE) {
      rule(s.center - s.pitch * 0.5f, s);
      rule(s.center + s.pitch * 0.5f, s);
    } else {
      rule(s.center, s);
    }
  }
}

/// One horizontal visual span `[x0, x1]` of a decorated text run on a single line.
struct VisualInterval {
  float x0 = 0.0f;
  float x1 = 0.0f;
};

/// Reusable collector that sorts visual intervals left-to-right and merges touching/overlapping runs.
struct VisualIntervals {
  std::vector<VisualInterval> items;

  void clear() noexcept { items.clear(); }
  void add(float a, float b) {
    const float lo = std::min(a, b), hi = std::max(a, b);
    if (hi > lo && std::isfinite(lo) && std::isfinite(hi)) items.push_back(VisualInterval{lo, hi});
  }
  void sort_and_merge(float eps = 0.5f) {
    if (items.size() <= 1u) return;
    std::sort(items.begin(), items.end(),
              [](const VisualInterval& a, const VisualInterval& b) { return a.x0 < b.x0; });
    size_t w = 0u;
    for (size_t r = 1u; r < items.size(); ++r) {
      if (items[r].x0 <= items[w].x1 + eps) {
        items[w].x1 = std::max(items[w].x1, items[r].x1);
      } else {
        items[++w] = items[r];
      }
    }
    items.resize(w + 1u);
  }
};

}  // namespace nv::host
