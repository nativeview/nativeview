// NV host runtime: text wrapping, resolved `TextStyle`, and zero-allocation typography inheritance.
#pragma once

#include <cmath>
#include <cstdint>
#include <string_view>

#include "../generated/nv_abi.generated.h"
#include "../generated/nv_tables.generated.h"
#include "bound_table.hpp"
#include "runtime_session.hpp"

namespace nv::host {

/// How a line breaker wraps text at the available width, from CSS `white-space`, `word-break`
/// and `overflow-wrap` (matching CSS Text 3 and the runtime measurer's contract).
enum class TextWrap : uint8_t {
  None,       // `white-space: nowrap | pre`: lines break only at `\n`
  Word,       // at word boundaries; an over-long word overflows (min-content = longest word)
  BreakWord,  // `overflow-wrap: break-word`: emergency break on overflow (min-content = longest word)
  Anywhere,   // `overflow-wrap: anywhere` / `word-break: break-word`: emergency break (min-content = 1 cluster)
  BreakAll,   // `word-break: break-all`: between any two characters (paint & min-content)
};

[[nodiscard]] constexpr TextWrap text_wrap(uint32_t white_space, uint32_t word_break, uint32_t overflow_wrap) noexcept {
  if (white_space == NV_WHITE_SPACE_NO_WRAP || white_space == NV_WHITE_SPACE_PRE) return TextWrap::None;
  if (word_break == NV_WORD_BREAK_BREAK_ALL) return TextWrap::BreakAll;
  if (word_break == NV_WORD_BREAK_BREAK_WORD || overflow_wrap == NV_OVERFLOW_WRAP_ANYWHERE) {
    return TextWrap::Anywhere;
  }
  if (overflow_wrap == NV_OVERFLOW_WRAP_BREAK_WORD) return TextWrap::BreakWord;
  return TextWrap::Word;
}

/// Effective wrap mode for a `max_width == 0` min-content probe (CSS Text 3 §5.5): soft wrap
/// opportunities from `overflow-wrap: break-word` do not shrink min-content (longest word, like
/// `Word`), whereas `Anywhere` and `BreakAll` allow breaking within words.
[[nodiscard]] constexpr TextWrap min_content_wrap(TextWrap wrap) noexcept {
  return wrap == TextWrap::BreakWord ? TextWrap::Word : wrap;
}

/// Fully resolved (inherited) text style.
struct TextStyle {
  uint32_t color = 0xFF000000u;
  float font_size = 16.0f;
  LengthValue line_height{NV_LENGTH_AUTO, 0.0f};
  float letter_spacing = 0.0f;
  std::string_view font_family;
  uint32_t font_family_res = 0u;  // `ResourceId` (`nv.res.text`), 0 = host default
  uint32_t max_lines = 0u;
  uint16_t font_weight = 400u;
  uint8_t font_style = NV_FONT_STYLE_NORMAL;
  uint8_t white_space = NV_WHITE_SPACE_NORMAL;
  uint8_t word_break = NV_WORD_BREAK_NORMAL;
  uint8_t overflow_wrap = NV_OVERFLOW_WRAP_NORMAL;
  uint8_t text_transform = NV_TEXT_TRANSFORM_NONE;
  uint8_t text_align = NV_TEXT_ALIGN_START;
  uint8_t text_decoration = 0u;
  uint8_t text_decoration_style = NV_TEXT_DECORATION_STYLE_SOLID;
  std::optional<uint32_t> text_decoration_color;
  LengthValue text_decoration_thickness{NV_LENGTH_AUTO, 0.0f};
  LengthValue text_underline_offset{NV_LENGTH_AUTO, 0.0f};
  uint8_t vertical_align = NV_VERTICAL_ALIGN_BASELINE;
  uint8_t user_select = NV_USER_SELECT_AUTO;
  uint32_t font_variations = 0u;  // `ResourceId` (`nv.res.font_variations`), 0 = none
  uint32_t font_features = 0u;    // `ResourceId` (`nv.res.font_features`), 0 = none

  [[nodiscard]] constexpr TextWrap wrap() const noexcept { return text_wrap(white_space, word_break, overflow_wrap); }

  friend bool operator==(const TextStyle&, const TextStyle&) noexcept = default;
};

/// Resolves a text-decoration length (`points` or `%` of `font_size`); other units and invalid values are `nullopt` (`auto`).
[[nodiscard]] inline std::optional<float> resolve_decoration_length(LengthValue l, float font_size,
                                                                    bool non_negative) noexcept {
  float pts = 0.0f;
  if (l.unit == NV_LENGTH_POINTS) pts = l.value;
  else if (l.unit == NV_LENGTH_PERCENT) pts = l.value * font_size / 100.0f;
  else return std::nullopt;
  if (!std::isfinite(pts) || (non_negative && pts < 0.0f)) return std::nullopt;
  return pts;
}

/// Applies node `r`'s explicit valid `nv.typography` fields to `s`. When `resolved` is non-null
/// (bottom-up inheritance), only fields whose explicit bit is not yet set in `*resolved` are applied.
inline void apply_typography_row(TextStyle& s, const RowRef& r, const SceneReader& scene,
                                 uint32_t* resolved = nullptr) noexcept {
  const auto take = [&](FieldSpec f, auto&& apply) noexcept {
    const uint32_t bit = uint32_t{1} << f.explicit_bit;
    if ((resolved == nullptr || (*resolved & bit) == 0u) && r.is_explicit(f) && apply() && resolved != nullptr) {
      *resolved |= bit;
    }
  };
  take(NV_TABLE_TYPOGRAPHY_COLOR, [&]() noexcept { s.color = r.bits(NV_TABLE_TYPOGRAPHY_COLOR); return true; });
  take(NV_TABLE_TYPOGRAPHY_FONT_SIZE, [&]() noexcept {
    const float sz = r.f32(NV_TABLE_TYPOGRAPHY_FONT_SIZE);
    if (!std::isfinite(sz) || sz < 0.0f) return false;
    s.font_size = sz;
    return true;
  });
  take(NV_TABLE_TYPOGRAPHY_LINE_HEIGHT, [&]() noexcept {
    const LengthValue lh = r.length(NV_TABLE_TYPOGRAPHY_LINE_HEIGHT);
    if (lh.unit == NV_LENGTH_AUTO) { s.line_height = LengthValue{NV_LENGTH_AUTO, 0.0f}; return true; }
    if (!std::isfinite(lh.value) || lh.value < 0.0f) return false;
    s.line_height = lh;
    return true;
  });
  take(NV_TABLE_TYPOGRAPHY_LETTER_SPACING, [&]() noexcept {
    const float ls = r.f32(NV_TABLE_TYPOGRAPHY_LETTER_SPACING);
    if (!std::isfinite(ls)) return false;
    s.letter_spacing = ls;
    return true;
  });
  take(NV_TABLE_TYPOGRAPHY_FONT_FAMILY, [&]() noexcept {
    s.font_family_res = r.bits(NV_TABLE_TYPOGRAPHY_FONT_FAMILY);
    s.font_family = scene.text_res(s.font_family_res);
    return true;
  });
  take(NV_TABLE_TYPOGRAPHY_MAX_LINES, [&]() noexcept { s.max_lines = r.opt_u32(NV_TABLE_TYPOGRAPHY_MAX_LINES).value_or(0u); return true; });
  take(NV_TABLE_TYPOGRAPHY_FONT_WEIGHT, [&]() noexcept { s.font_weight = static_cast<uint16_t>(r.bits(NV_TABLE_TYPOGRAPHY_FONT_WEIGHT)); return true; });
  take(NV_TABLE_TYPOGRAPHY_FONT_STYLE, [&]() noexcept { s.font_style = static_cast<uint8_t>(r.bits(NV_TABLE_TYPOGRAPHY_FONT_STYLE)); return true; });
  take(NV_TABLE_TYPOGRAPHY_WHITE_SPACE, [&]() noexcept { s.white_space = static_cast<uint8_t>(r.bits(NV_TABLE_TYPOGRAPHY_WHITE_SPACE)); return true; });
  take(NV_TABLE_TYPOGRAPHY_WORD_BREAK, [&]() noexcept { s.word_break = static_cast<uint8_t>(r.bits(NV_TABLE_TYPOGRAPHY_WORD_BREAK)); return true; });
  take(NV_TABLE_TYPOGRAPHY_OVERFLOW_WRAP, [&]() noexcept { s.overflow_wrap = static_cast<uint8_t>(r.bits(NV_TABLE_TYPOGRAPHY_OVERFLOW_WRAP)); return true; });
  take(NV_TABLE_TYPOGRAPHY_TEXT_TRANSFORM, [&]() noexcept { s.text_transform = static_cast<uint8_t>(r.bits(NV_TABLE_TYPOGRAPHY_TEXT_TRANSFORM)); return true; });
  take(NV_TABLE_TYPOGRAPHY_TEXT_ALIGN, [&]() noexcept { s.text_align = static_cast<uint8_t>(r.bits(NV_TABLE_TYPOGRAPHY_TEXT_ALIGN)); return true; });
  take(NV_TABLE_TYPOGRAPHY_TEXT_DECORATION, [&]() noexcept { s.text_decoration = static_cast<uint8_t>(r.bits(NV_TABLE_TYPOGRAPHY_TEXT_DECORATION)); return true; });
  take(NV_TABLE_TYPOGRAPHY_TEXT_DECORATION_STYLE, [&]() noexcept { s.text_decoration_style = static_cast<uint8_t>(r.bits(NV_TABLE_TYPOGRAPHY_TEXT_DECORATION_STYLE)); return true; });
  take(NV_TABLE_TYPOGRAPHY_TEXT_DECORATION_COLOR, [&]() noexcept { s.text_decoration_color = r.opt_bits(NV_TABLE_TYPOGRAPHY_TEXT_DECORATION_COLOR); return true; });
  take(NV_TABLE_TYPOGRAPHY_TEXT_DECORATION_THICKNESS, [&]() noexcept {
    const LengthValue l = r.length(NV_TABLE_TYPOGRAPHY_TEXT_DECORATION_THICKNESS);
    s.text_decoration_thickness = (l.unit != NV_LENGTH_AUTO && std::isfinite(l.value) && l.value >= 0.0f)
                                      ? l : LengthValue{NV_LENGTH_AUTO, 0.0f};
    return true;
  });
  take(NV_TABLE_TYPOGRAPHY_TEXT_UNDERLINE_OFFSET, [&]() noexcept {
    const LengthValue l = r.length(NV_TABLE_TYPOGRAPHY_TEXT_UNDERLINE_OFFSET);
    s.text_underline_offset = (l.unit != NV_LENGTH_AUTO && std::isfinite(l.value))
                                  ? l : LengthValue{NV_LENGTH_AUTO, 0.0f};
    return true;
  });
  take(NV_TABLE_TYPOGRAPHY_VERTICAL_ALIGN, [&]() noexcept { s.vertical_align = static_cast<uint8_t>(r.bits(NV_TABLE_TYPOGRAPHY_VERTICAL_ALIGN)); return true; });
  take(NV_TABLE_TYPOGRAPHY_USER_SELECT, [&]() noexcept { s.user_select = static_cast<uint8_t>(r.bits(NV_TABLE_TYPOGRAPHY_USER_SELECT)); return true; });
  take(NV_TABLE_TYPOGRAPHY_FONT_VARIATIONS, [&]() noexcept { s.font_variations = r.bits(NV_TABLE_TYPOGRAPHY_FONT_VARIATIONS); return true; });
  take(NV_TABLE_TYPOGRAPHY_FONT_FEATURES, [&]() noexcept { s.font_features = r.bits(NV_TABLE_TYPOGRAPHY_FONT_FEATURES); return true; });
}

/// `parent` with node `index`'s explicit typography applied.
[[nodiscard]] inline TextStyle inherit_text_style(const TextStyle& parent, const BoundTable& typography,
                                                  const SceneReader& scene, uint32_t index) noexcept {
  TextStyle s = parent;
  if (const RowRef r = typography.at(index); r.present()) apply_typography_row(s, r, scene);
  return s;
}

/// Zero-allocation bottom-up resolution of all inherited `nv.typography` fields for node `idx`.
[[nodiscard]] inline TextStyle resolve_inherited_text_style(const SceneReader& scene, const BoundTable& typography,
                                                            uint32_t idx) noexcept {
  TextStyle s{};
  constexpr uint32_t kAllFields =
      (uint32_t{1} << NV_TABLE_TYPOGRAPHY_COLOR.explicit_bit) |
      (uint32_t{1} << NV_TABLE_TYPOGRAPHY_FONT_SIZE.explicit_bit) |
      (uint32_t{1} << NV_TABLE_TYPOGRAPHY_LINE_HEIGHT.explicit_bit) |
      (uint32_t{1} << NV_TABLE_TYPOGRAPHY_LETTER_SPACING.explicit_bit) |
      (uint32_t{1} << NV_TABLE_TYPOGRAPHY_FONT_FAMILY.explicit_bit) |
      (uint32_t{1} << NV_TABLE_TYPOGRAPHY_MAX_LINES.explicit_bit) |
      (uint32_t{1} << NV_TABLE_TYPOGRAPHY_FONT_WEIGHT.explicit_bit) |
      (uint32_t{1} << NV_TABLE_TYPOGRAPHY_FONT_STYLE.explicit_bit) |
      (uint32_t{1} << NV_TABLE_TYPOGRAPHY_WHITE_SPACE.explicit_bit) |
      (uint32_t{1} << NV_TABLE_TYPOGRAPHY_WORD_BREAK.explicit_bit) |
      (uint32_t{1} << NV_TABLE_TYPOGRAPHY_OVERFLOW_WRAP.explicit_bit) |
      (uint32_t{1} << NV_TABLE_TYPOGRAPHY_TEXT_TRANSFORM.explicit_bit) |
      (uint32_t{1} << NV_TABLE_TYPOGRAPHY_TEXT_ALIGN.explicit_bit) |
      (uint32_t{1} << NV_TABLE_TYPOGRAPHY_TEXT_DECORATION.explicit_bit) |
      (uint32_t{1} << NV_TABLE_TYPOGRAPHY_TEXT_DECORATION_STYLE.explicit_bit) |
      (uint32_t{1} << NV_TABLE_TYPOGRAPHY_TEXT_DECORATION_COLOR.explicit_bit) |
      (uint32_t{1} << NV_TABLE_TYPOGRAPHY_TEXT_DECORATION_THICKNESS.explicit_bit) |
      (uint32_t{1} << NV_TABLE_TYPOGRAPHY_TEXT_UNDERLINE_OFFSET.explicit_bit) |
      (uint32_t{1} << NV_TABLE_TYPOGRAPHY_VERTICAL_ALIGN.explicit_bit) |
      (uint32_t{1} << NV_TABLE_TYPOGRAPHY_USER_SELECT.explicit_bit) |
      (uint32_t{1} << NV_TABLE_TYPOGRAPHY_FONT_VARIATIONS.explicit_bit) |
      (uint32_t{1} << NV_TABLE_TYPOGRAPHY_FONT_FEATURES.explicit_bit);
  uint32_t resolved = 0u;
  for (uint32_t cur = idx, depth = 0u; depth < scene.node_capacity() && scene.is_live(cur) && resolved != kAllFields;
       ++depth) {
    if (const RowRef r = typography.at(cur); r.present()) apply_typography_row(s, r, scene, &resolved);
    const NvNodeRow* row = scene.row(cur);
    if (row == nullptr || row->parent == 0u || node_index(row->parent) == cur) break;
    cur = node_index(row->parent);
  }
  return s;
}

/// Inline placeholder bit on `NvTextRun::run_flags` (`NV_TEXT_RUN_FLAG_PLACEHOLDER`).
inline constexpr uint8_t kTextRunFlagPlaceholder = 1u << 0u;
/// Paragraph span flag indicating at least one placeholder run (`NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS`).
inline constexpr uint8_t kParagraphFlagHasPlaceholders = 1u << 3u;

/// `true` when a text node must paint its compiled runs rather than its plain node text style:
/// several runs, a placeholder run, or one run core resolved differently from the node's own
/// inherited style (its color, e.g. a list marker's `::marker` color; hidden, highlighted, font
/// settings, or a superscript / subscript size and baseline shift).
[[nodiscard]] inline bool paragraph_needs_runs(const NvTextParagraphView& para, const TextStyle& style) noexcept {
  if (para.runs == nullptr || para.run_count == 0u) return false;
  if (para.run_count > 1u || (para.flags & kParagraphFlagHasPlaceholders) != 0u) return true;
  const NvTextRun& r = para.runs[0];
  return r.color != style.color || (r.run_flags & (NV_TEXT_RUN_FLAG_HIDDEN | kTextRunFlagPlaceholder)) != 0u ||
         (r.background >> 24u) != 0u || r.font_family != style.font_family_res ||
         r.font_variations != style.font_variations || r.font_features != style.font_features ||
         r.baseline_shift != 0.0f || r.font_size != style.font_size || r.text_decoration != style.text_decoration ||
         r.text_decoration_style != style.text_decoration_style ||
         (r.text_decoration != 0u && r.text_decoration_set != 0u);
}

/// Zero-allocation lookup of the nearest inherited `nv.typography.color` along `idx`'s ancestors.
[[nodiscard]] inline uint32_t resolve_inherited_text_color(const SceneReader& scene, const BoundTable& typography,
                                                           uint32_t idx) noexcept {
  for (uint32_t cur = idx, depth = 0u; depth < scene.node_capacity() && scene.is_live(cur); ++depth) {
    if (const RowRef r = typography.at(cur); r.present() && r.is_explicit(NV_TABLE_TYPOGRAPHY_COLOR)) {
      return r.bits(NV_TABLE_TYPOGRAPHY_COLOR);
    }
    const NvNodeRow* row = scene.row(cur);
    if (row == nullptr || row->parent == 0u || node_index(row->parent) == cur) break;
    cur = node_index(row->parent);
  }
  return 0xFF000000u;
}

}  // namespace nv::host
