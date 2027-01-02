// DirectWrite text layout and measurement for the Windows host (Windows only).
//
// `DirectWriteTextMeasurer` is installed as the runtime's paragraph measurer (`measure_trampoline`
// matches `NvRuntimeMeasureParagraphFn`) and builds the `IDWriteTextLayout`s the Direct2D painter
// draws. Both go through `create_layout` with `TextPaint` plus per-run DirectWrite ranges so
// measured and painted text agree on family, size, weight, style, letter spacing, line height,
// white-space, and max lines.
#pragma once

#if !defined(_WIN32)
#error "NvWinTextMeasurer.hpp is Windows-only"
#endif

#include <nv/windows/placeholder_inline_object.hpp>
#include <nv/windows/visual_tree.hpp>

#include <nv/host/font_family.hpp>
#include <nv/host/utf16.hpp>

#include <dwrite.h>
#include <dwrite_1.h>
#include <dwrite_3.h>
#include <windows.h>

#include <algorithm>
#include <bit>
#include <cmath>
#include <limits>
#include <list>
#include <string>
#include <string_view>
#include <unordered_map>
#include <vector>

namespace nv::win {

class DirectWriteTextMeasurer {
 public:
  DirectWriteTextMeasurer() {
    (void)::DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, __uuidof(IDWriteFactory),
                                reinterpret_cast<IUnknown**>(&factory_));
    wchar_t locale[LOCALE_NAME_MAX_LENGTH] = {};
    if (::GetUserDefaultLocaleName(locale, LOCALE_NAME_MAX_LENGTH) > 0) locale_ = locale;
  }
  ~DirectWriteTextMeasurer() {
    for (auto& [key, entry] : formats_) entry.format->Release();
    if (factory_ != nullptr) factory_->Release();
  }
  DirectWriteTextMeasurer(const DirectWriteTextMeasurer&) = delete;
  DirectWriteTextMeasurer& operator=(const DirectWriteTextMeasurer&) = delete;

  [[nodiscard]] bool valid() const noexcept { return factory_ != nullptr; }
  [[nodiscard]] IDWriteFactory* factory() const noexcept { return factory_; }

  /// Layout of `text` styled by `style` in a `max_width` x `max_height` box (<= 0 / non-finite:
  /// unconstrained); the caller `Release()`s it. `nullptr` for empty text or DirectWrite failure.
  [[nodiscard]] IDWriteTextLayout* create_layout(std::string_view text, const TextPaint& style, float max_width,
                                                 float max_height) const {
    if (factory_ == nullptr || text.empty()) return nullptr;
    const std::wstring w = host::utf8_to_wstring_lossy(text);
    if (w.empty() || w.size() > std::numeric_limits<UINT32>::max()) return nullptr;
    IDWriteTextFormat* fmt = format(style);
    if (fmt == nullptr) return nullptr;
    const bool bounded_w = std::isfinite(max_width) && max_width > 0.0f;
    const bool bounded_h = std::isfinite(max_height) && max_height > 0.0f;
    IDWriteTextLayout* layout = nullptr;
    if (FAILED(factory_->CreateTextLayout(w.c_str(), static_cast<UINT32>(w.size()), fmt,
                                          bounded_w ? std::min(max_width, kUnbounded) : kUnbounded,
                                          bounded_h ? std::min(max_height, kUnbounded) : kUnbounded, &layout))) {
      return nullptr;
    }
    const DWRITE_TEXT_RANGE all{0u, static_cast<UINT32>(w.size())};
    (void)layout->SetWordWrapping(bounded_w ? word_wrapping(style.wrap()) : DWRITE_WORD_WRAPPING_NO_WRAP);
    (void)layout->SetTextAlignment(alignment(style.text_align));
    const bool solid_deco = style.text_decoration_style == NV_TEXT_DECORATION_STYLE_SOLID;
    if (solid_deco && (style.text_decoration & NV_TEXT_DECORATION_UNDERLINE) != 0u) (void)layout->SetUnderline(TRUE, all);
    if (solid_deco && (style.text_decoration & NV_TEXT_DECORATION_LINE_THROUGH) != 0u) (void)layout->SetStrikethrough(TRUE, all);
    if (style.letter_spacing != 0.0f) {
      IDWriteTextLayout1* l1 = nullptr;
      if (SUCCEEDED(layout->QueryInterface(__uuidof(IDWriteTextLayout1), reinterpret_cast<void**>(&l1)))) {
        (void)l1->SetCharacterSpacing(0.0f, style.letter_spacing, 0.0f, all);
        l1->Release();
      }
    }
    if (const float lh = line_height(style); lh > 0.0f) {
      (void)layout->SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, lh, lh * 0.8f);
    }
    if (!style.font_features.empty()) apply_features(layout, style.font_features, all);
    if (style.max_lines > 0u) clamp_lines(layout, style.max_lines);
    return layout;
  }

  /// Applies per-run typography overrides and inline widget placeholders onto a `IDWriteTextLayout`.
  void apply_paragraph_runs(IDWriteTextLayout* layout, const NvTextParagraphView& para) const {
    if (layout == nullptr || para.run_count == 0u || para.runs == nullptr) return;
    if (para.run_count <= 1u && (para.flags & host::kParagraphFlagHasPlaceholders) == 0u &&
        (para.runs[0].run_flags & host::kTextRunFlagPlaceholder) == 0u) return;
    IDWriteTextLayout1* l1 = nullptr;
    (void)layout->QueryInterface(__uuidof(IDWriteTextLayout1), reinterpret_cast<void**>(&l1));
    IDWriteTextLayout4* l4 = nullptr;
    (void)layout->QueryInterface(__uuidof(IDWriteTextLayout4), reinterpret_cast<void**>(&l4));
    UINT32 u16_pos = 0u;
    for (uint32_t i = 0u; i < para.run_count; ++i) {
      const NvTextRun& run = para.runs[i];
      const std::wstring piece = host::utf8_to_wstring_lossy(host::run_text_view(para, run));
      const UINT32 len = static_cast<UINT32>(piece.size());
      if (len > 0u && (run.run_flags & host::kTextRunFlagPlaceholder) != 0u) {
        auto* obj = new NvPlaceholderInlineObject(run.font_size, run.line_height, run.line_height_unit);
        (void)layout->SetInlineObject(obj, DWRITE_TEXT_RANGE{u16_pos, len});
        obj->Release();
      } else if (i > 0u && len > 0u) {
        const DWRITE_TEXT_RANGE range{u16_pos, len};
        const std::wstring fam = resolve_family(host::run_font_family_view(para, run));
        (void)layout->SetFontFamilyName(fam.c_str(), range);
        (void)layout->SetFontSize(std::clamp(run.font_size, 1.0f, kMaxFontSize), range);
        (void)layout->SetFontWeight(static_cast<DWRITE_FONT_WEIGHT>(std::clamp<int>(run.font_weight, 1, 999)), range);
        const DWRITE_FONT_STYLE st = run.font_style == NV_FONT_STYLE_ITALIC    ? DWRITE_FONT_STYLE_ITALIC
                                     : run.font_style == NV_FONT_STYLE_OBLIQUE ? DWRITE_FONT_STYLE_OBLIQUE
                                                                                : DWRITE_FONT_STYLE_NORMAL;
        (void)layout->SetFontStyle(st, range);
        const bool solid_deco = run.text_decoration_style == NV_TEXT_DECORATION_STYLE_SOLID;
        (void)layout->SetUnderline(solid_deco && (run.text_decoration & NV_TEXT_DECORATION_UNDERLINE) != 0u ? TRUE : FALSE, range);
        (void)layout->SetStrikethrough(solid_deco && (run.text_decoration & NV_TEXT_DECORATION_LINE_THROUGH) != 0u ? TRUE : FALSE,
                                       range);
        if (l1 != nullptr && run.letter_spacing != 0.0f) (void)l1->SetCharacterSpacing(0.0f, run.letter_spacing, 0.0f, range);
        if (l4 != nullptr && para.font_settings != nullptr) apply_run_variations(l4, host::run_variations(para, run), range);
        if (para.font_settings != nullptr) apply_features(layout, host::run_features(para, run), range);
      }
      u16_pos += len;
    }
    if (l4 != nullptr) l4->Release();
    if (l1 != nullptr) l1->Release();
  }

  /// Applies owned per-run typography overrides (`WinTextRun`) and placeholders onto a painted `IDWriteTextLayout`.
  void apply_owned_runs(IDWriteTextLayout* layout, std::string_view text, std::span<const WinTextRun> runs) const {
    if (layout == nullptr || runs.empty()) return;
    IDWriteTextLayout1* l1 = nullptr;
    (void)layout->QueryInterface(__uuidof(IDWriteTextLayout1), reinterpret_cast<void**>(&l1));
    IDWriteTextLayout4* l4 = nullptr;
    (void)layout->QueryInterface(__uuidof(IDWriteTextLayout4), reinterpret_cast<void**>(&l4));
    UINT32 u16_pos = 0u;
    for (const WinTextRun& run : runs) {
      if (static_cast<size_t>(run.text_off) + static_cast<size_t>(run.text_len) > text.size()) continue;
      const std::wstring piece = host::utf8_to_wstring_lossy(text.substr(run.text_off, run.text_len));
      const UINT32 len = static_cast<UINT32>(piece.size());
      if (len > 0u && (run.flags & host::kTextRunFlagPlaceholder) != 0u) {
        auto* obj = new NvPlaceholderInlineObject(run.font_size, run.line_height, run.line_height_unit);
        (void)layout->SetInlineObject(obj, DWRITE_TEXT_RANGE{u16_pos, len});
        obj->Release();
      } else if (len > 0u) {
        const DWRITE_TEXT_RANGE range{u16_pos, len};
        const std::wstring fam = resolve_family(run.font_family);
        (void)layout->SetFontFamilyName(fam.c_str(), range);
        (void)layout->SetFontSize(std::clamp(run.font_size, 1.0f, kMaxFontSize), range);
        (void)layout->SetFontWeight(static_cast<DWRITE_FONT_WEIGHT>(std::clamp<int>(run.font_weight, 1, 999)), range);
        const DWRITE_FONT_STYLE st = run.font_style == NV_FONT_STYLE_ITALIC    ? DWRITE_FONT_STYLE_ITALIC
                                     : run.font_style == NV_FONT_STYLE_OBLIQUE ? DWRITE_FONT_STYLE_OBLIQUE
                                                                                : DWRITE_FONT_STYLE_NORMAL;
        (void)layout->SetFontStyle(st, range);
        const bool hidden = (run.flags & NV_TEXT_RUN_FLAG_HIDDEN) != 0u;
        const uint8_t native_deco = hidden ? uint8_t{0} : static_cast<uint8_t>(run.text_decoration & ~run.lines.custom_lines());
        const bool solid_deco = run.text_decoration_style == NV_TEXT_DECORATION_STYLE_SOLID;
        (void)layout->SetUnderline(solid_deco && (native_deco & NV_TEXT_DECORATION_UNDERLINE) != 0u ? TRUE : FALSE, range);
        (void)layout->SetStrikethrough(solid_deco && (native_deco & NV_TEXT_DECORATION_LINE_THROUGH) != 0u ? TRUE : FALSE,
                                       range);
        if (l1 != nullptr && run.letter_spacing != 0.0f) (void)l1->SetCharacterSpacing(0.0f, run.letter_spacing, 0.0f, range);
        if (l4 != nullptr) apply_run_variations(l4, run.font_variations, range);
        apply_features(layout, run.font_features, range);
      }
      u16_pos += len;
    }
    if (l4 != nullptr) l4->Release();
    if (l1 != nullptr) l1->Release();
  }

  static const NvTextRun& first_text_run(const NvTextParagraphView& para, const NvTextRun& fallback) noexcept {
    if (para.run_count > 0u && para.runs != nullptr) {
      for (uint32_t i = 0u; i < para.run_count; ++i) {
        if ((para.runs[i].run_flags & host::kTextRunFlagPlaceholder) == 0u) return para.runs[i];
      }
    }
    return fallback;
  }

  [[nodiscard]] IDWriteTextLayout* create_measured_layout(const NvTextParagraphView& para, float max_width,
                                                          float& resolved_max_w) const {
    const std::string_view text = host::str_view(para.text);
    resolved_max_w = max_width;
    if (text.empty()) return nullptr;
    const NvTextRun fallback = host::make_text_run(0u, static_cast<uint32_t>(text.size()), 16.0f, 400u);
    const TextPaint paint = TextPaint::from(para, first_text_run(para, fallback));
    const host::TextWrap wrap = paint.wrap();
    const bool min_content = max_width == 0.0f && wrap != host::TextWrap::None;
    const host::TextWrap probe_wrap = min_content ? host::min_content_wrap(wrap) : wrap;
    TextPaint probe = paint;
    if (min_content && wrap == host::TextWrap::BreakWord) {
      probe.overflow_wrap = NV_OVERFLOW_WRAP_NORMAL;
      probe.word_break = NV_WORD_BREAK_NORMAL;
    }
    IDWriteTextLayout* layout = create_layout(text, probe, min_content ? kNarrowest : max_width, 0.0f);
    if (layout == nullptr) return nullptr;
    apply_paragraph_runs(layout, para);
    FLOAT min_width = 0.0f;
    if (min_content && probe_wrap == host::TextWrap::Word && SUCCEEDED(layout->DetermineMinWidth(&min_width)) &&
        min_width > 0.0f) {
      layout->Release();
      resolved_max_w = std::ceil(min_width);
      layout = create_layout(text, probe, resolved_max_w, 0.0f);
      if (layout == nullptr) return nullptr;
      apply_paragraph_runs(layout, para);
    }
    return layout;
  }

  /// Measured size in DIPs of an attributed paragraph (`NvRuntimeMeasureParagraphFn` contract;
  /// `max_width` INFINITY = unconstrained).
  [[nodiscard]] NvIntrinsicSize measure_paragraph(const NvTextParagraphView& para, float max_width) const {
    float resolved_max_w = max_width;
    IDWriteTextLayout* layout = create_measured_layout(para, max_width, resolved_max_w);
    if (layout == nullptr) return NvIntrinsicSize{0.0f, 0.0f};
    DWRITE_TEXT_METRICS m{};
    const HRESULT hr = layout->GetMetrics(&m);
    layout->Release();
    if (FAILED(hr)) return NvIntrinsicSize{0.0f, 0.0f};
    float w = std::ceil(std::max(m.width, m.widthIncludingTrailingWhitespace));
    if (std::isfinite(resolved_max_w) && resolved_max_w > 0.0f) w = std::min(w, resolved_max_w);
    return NvIntrinsicSize{std::isfinite(w) ? w : 0.0f, std::isfinite(m.height) ? std::ceil(m.height) : 0.0f};
  }

  /// DirectWrite hit-test of an attributed paragraph at paragraph-local `(x, y)` inside `box_width`;
  /// returns the owning run's `NodeId`, or `0` on miss / trailing whitespace / `HIDDEN` run.
  [[nodiscard]] uint32_t hit_test_paragraph(const NvTextParagraphView& para, float box_width, float x, float y) const {
    const std::string_view text = host::str_view(para.text);
    if (text.empty() || para.runs == nullptr || para.run_count == 0u || !std::isfinite(x) || !std::isfinite(y) ||
        x < 0.0f || y < 0.0f) {
      return 0u;
    }
    const NvTextRun fallback = host::make_text_run(0u, static_cast<uint32_t>(text.size()), 16.0f, 400u);
    const TextPaint paint = TextPaint::from(para, first_text_run(para, fallback));
    const float w = (paint.wrap() != host::TextWrap::None && std::isfinite(box_width) && box_width > 0.0f) ? box_width
                                                                                                           : 0.0f;
    IDWriteTextLayout* layout = create_layout(text, paint, w, 0.0f);
    if (layout == nullptr) return 0u;
    apply_paragraph_runs(layout, para);
    BOOL is_trailing = FALSE;
    BOOL is_inside = FALSE;
    DWRITE_HIT_TEST_METRICS metrics{};
    const HRESULT hr = layout->HitTestPoint(x, y, &is_trailing, &is_inside, &metrics);
    layout->Release();
    if (FAILED(hr) || !is_inside) return 0u;
    UINT32 u16_pos = 0u;
    for (uint32_t i = 0u; i < para.run_count; ++i) {
      const NvTextRun& run = para.runs[i];
      const UINT32 len = static_cast<UINT32>(host::utf8_to_wstring_lossy(host::run_text_view(para, run)).size());
      if (metrics.textPosition >= u16_pos && metrics.textPosition < u16_pos + len) {
        return (run.run_flags & NV_TEXT_RUN_FLAG_HIDDEN) != 0u ? 0u : run.node_id;
      }
      u16_pos += len;
    }
    return 0u;
  }

  static void measure_trampoline(void* ctx, const NvTextParagraphView* para, float max_width,
                                 float* out_width, float* out_height) {
    if (para == nullptr) return;
    const NvIntrinsicSize s = static_cast<const DirectWriteTextMeasurer*>(ctx)->measure_paragraph(*para, max_width);
    *out_width = s.width;
    *out_height = s.height;
  }

  static uint32_t hit_test_trampoline(void* ctx, const NvTextParagraphView* para, float box_width, float x, float y) {
    if (para == nullptr) return 0u;
    return static_cast<const DirectWriteTextMeasurer*>(ctx)->hit_test_paragraph(*para, box_width, x, y);
  }

  /// DirectWrite inline placeholder layout (`NvRuntimeLayoutParagraphPlaceholdersFn` contract).
  void layout_paragraph_placeholders(const NvTextParagraphView& para, float max_width,
                                     NvPlaceholderLayout* out_places, uint32_t out_cap,
                                     uint32_t* out_count, float* out_width, float* out_height) const {
    if (out_count != nullptr) *out_count = 0u;
    if (out_width != nullptr) *out_width = 0.0f;
    if (out_height != nullptr) *out_height = 0.0f;
    float resolved_max_w = max_width;
    IDWriteTextLayout* layout = create_measured_layout(para, max_width, resolved_max_w);
    if (layout == nullptr) return;
    DWRITE_TEXT_METRICS m{};
    if (SUCCEEDED(layout->GetMetrics(&m))) {
      float w = std::ceil(std::max(m.width, m.widthIncludingTrailingWhitespace));
      if (std::isfinite(resolved_max_w) && resolved_max_w > 0.0f) w = std::min(w, resolved_max_w);
      if (out_width != nullptr) *out_width = std::isfinite(w) ? w : 0.0f;
      if (out_height != nullptr) *out_height = std::isfinite(m.height) ? std::ceil(m.height) : 0.0f;
    }
    std::vector<DWRITE_LINE_METRICS> lines;
    if (m.lineCount > 0u) {
      lines.resize(m.lineCount);
      UINT32 actual_lines = 0u;
      if (FAILED(layout->GetLineMetrics(lines.data(), m.lineCount, &actual_lines))) {
        lines.clear();
      } else {
        lines.resize(std::min<UINT32>(actual_lines, m.lineCount));
      }
    }
    uint32_t written = 0u;
    UINT32 u16_pos = 0u;
    for (uint32_t i = 0u; i < para.run_count && para.runs != nullptr; ++i) {
      const NvTextRun& run = para.runs[i];
      const bool is_ph = (run.run_flags & host::kTextRunFlagPlaceholder) != 0u;
      const UINT32 len = is_ph ? 1u : static_cast<UINT32>(host::utf8_to_wstring_lossy(host::run_text_view(para, run)).size());
      if (is_ph && out_places != nullptr && written < out_cap) {
        FLOAT px = 0.0f, py = 0.0f;
        DWRITE_HIT_TEST_METRICS hm{};
        if (SUCCEEDED(layout->HitTestTextPosition(u16_pos, FALSE, &px, &py, &hm))) {
          const float pw = (std::isfinite(run.font_size) && run.font_size > 0.0f) ? run.font_size : 0.0f;
          const float ph = (std::isfinite(run.line_height) && run.line_height > 0.0f) ? run.line_height : 0.0f;
          float top_y = hm.top;
          UINT32 line_start = 0u;
          float line_y = 0.0f;
          for (const DWRITE_LINE_METRICS& lm : lines) {
            if (u16_pos >= line_start && u16_pos < line_start + lm.length) {
              top_y = line_y + lm.baseline - NvPlaceholderInlineObject::compute_baseline(ph, run.line_height_unit);
              break;
            }
            line_start += lm.length;
            line_y += lm.height;
          }
          out_places[written++] = NvPlaceholderLayout{run.node_id, hm.left, top_y, pw, ph};
        }
      }
      u16_pos += len;
    }
    if (out_count != nullptr) *out_count = written;
    layout->Release();
  }

  static void layout_placeholders_trampoline(void* ctx, const NvTextParagraphView* para, float max_width,
                                             NvPlaceholderLayout* out_places, uint32_t out_cap,
                                             uint32_t* out_count, float* out_width, float* out_height) {
    if (para == nullptr) return;
    static_cast<const DirectWriteTextMeasurer*>(ctx)->layout_paragraph_placeholders(
        *para, max_width, out_places, out_cap, out_count, out_width, out_height);
  }

  /// First installed family of the CSS list `list` (unquoted generics, ASCII case-insensitive,
  /// mapped to Windows' defaults), else Segoe UI: `CreateTextFormat` and GDI's `CreateFontW` take
  /// one name and silently substitute unknown ones (the painter, the measurer, and the native
  /// EDIT controls all resolve through this).
  [[nodiscard]] std::wstring resolve_family(std::string_view list) const {
    std::wstring found;
    IDWriteFontCollection* fonts = nullptr;
    if (factory_ == nullptr || FAILED(factory_->GetSystemFontCollection(&fonts, FALSE)) || fonts == nullptr) {
      return L"Segoe UI";
    }
    host::for_each_font_family(list, [&](std::string_view name, bool quoted) {
      const wchar_t* generic = quoted ? nullptr : generic_face(host::generic_font_family(name));
      const std::wstring candidate = generic != nullptr ? std::wstring(generic) : host::utf8_to_wstring_lossy(name);
      UINT32 index = 0u;
      BOOL exists = FALSE;
      if (SUCCEEDED(fonts->FindFamilyName(candidate.c_str(), &index, &exists)) && exists) found = candidate;
      return found.empty();
    });
    fonts->Release();
    return found.empty() ? std::wstring(L"Segoe UI") : found;
  }

 private:
  /// OpenType features of `range`, on top of the defaults like CSS `font-feature-settings`. Any
  /// `IDWriteTypography` replaces DirectWrite's default discretionary features (an empty one
  /// turns kerning and ligatures off), so a list re-adds `kern`, `liga`, `clig` and `calt` unless
  /// it sets them itself, and an empty list sets none. Tags are `DWRITE_MAKE_OPENTYPE_TAG` (first
  /// character in the low byte).
  void apply_features(IDWriteTextLayout* layout, std::span<const host::FontSetting> features,
                      DWRITE_TEXT_RANGE range) const {
    if (features.empty()) {
      (void)layout->SetTypography(nullptr, range);
      return;
    }
    IDWriteTypography* typography = nullptr;
    if (factory_ == nullptr || FAILED(factory_->CreateTypography(&typography)) || typography == nullptr) return;
    constexpr DWRITE_FONT_FEATURE_TAG kDefaults[] = {
        DWRITE_FONT_FEATURE_TAG_KERNING, DWRITE_FONT_FEATURE_TAG_STANDARD_LIGATURES,
        DWRITE_FONT_FEATURE_TAG_CONTEXTUAL_LIGATURES, DWRITE_FONT_FEATURE_TAG_CONTEXTUAL_ALTERNATES};
    for (const DWRITE_FONT_FEATURE_TAG tag : kDefaults) {
      const bool set = std::ranges::any_of(
          features, [tag](const host::FontSetting& f) { return static_cast<DWRITE_FONT_FEATURE_TAG>(f.tag_le_u32()) == tag; });
      if (!set) (void)typography->AddFontFeature(DWRITE_FONT_FEATURE{tag, 1u});
    }
    for (const host::FontSetting& f : features) {
      (void)typography->AddFontFeature(DWRITE_FONT_FEATURE{static_cast<DWRITE_FONT_FEATURE_TAG>(f.tag_le_u32()),
                                                           static_cast<UINT32>(f.value)});
    }
    (void)layout->SetTypography(typography, range);
    typography->Release();
  }

  static void apply_run_variations(IDWriteTextLayout4* l4, std::span<const host::FontSetting> axes,
                                   DWRITE_TEXT_RANGE range) {
    if (axes.empty()) {
      (void)l4->SetFontAxisValues(nullptr, 0u, range);
      return;
    }
    std::vector<DWRITE_FONT_AXIS_VALUE> dw_axes;
    dw_axes.reserve(axes.size());
    for (const host::FontSetting& a : axes) {
      const auto ch = a.tag_chars();
      dw_axes.push_back(DWRITE_FONT_AXIS_VALUE{DWRITE_MAKE_FONT_AXIS_TAG(ch[0], ch[1], ch[2], ch[3]), a.value});
    }
    (void)l4->SetFontAxisValues(dw_axes.data(), static_cast<UINT32>(dw_axes.size()), range);
  }

  /// Windows' face of a CSS generic family (Chromium's defaults); null for a named family.
  static const wchar_t* generic_face(host::GenericFamily generic) noexcept {
    switch (generic) {
      case host::GenericFamily::Serif: return L"Times New Roman";
      case host::GenericFamily::SansSerif:
      case host::GenericFamily::SystemUi: return L"Segoe UI";
      case host::GenericFamily::Monospace: return L"Consolas";
      case host::GenericFamily::Cursive: return L"Comic Sans MS";
      case host::GenericFamily::Fantasy: return L"Impact";
      case host::GenericFamily::None: break;
    }
    return nullptr;
  }

  /// DirectWrite wrapping of a resolved `TextWrap` (`WHOLE_WORD`: an over-long word overflows,
  /// as CSS `normal`; `CHARACTER`: `break-all`; `EMERGENCY_BREAK`: words, else characters).
  static DWRITE_WORD_WRAPPING word_wrapping(host::TextWrap wrap) noexcept {
    switch (wrap) {
      case host::TextWrap::None: return DWRITE_WORD_WRAPPING_NO_WRAP;
      case host::TextWrap::Word: return DWRITE_WORD_WRAPPING_WHOLE_WORD;
      case host::TextWrap::BreakWord:
      case host::TextWrap::Anywhere: return DWRITE_WORD_WRAPPING_EMERGENCY_BREAK;
      case host::TextWrap::BreakAll: return DWRITE_WORD_WRAPPING_CHARACTER;
    }
    return DWRITE_WORD_WRAPPING_WRAP;
  }

  static DWRITE_TEXT_ALIGNMENT alignment(uint8_t align) noexcept {
    switch (align) {
      case NV_TEXT_ALIGN_CENTER: return DWRITE_TEXT_ALIGNMENT_CENTER;
      case NV_TEXT_ALIGN_END:
      case NV_TEXT_ALIGN_RIGHT: return DWRITE_TEXT_ALIGNMENT_TRAILING;
      case NV_TEXT_ALIGN_JUSTIFY: return DWRITE_TEXT_ALIGNMENT_JUSTIFIED;
      default: return DWRITE_TEXT_ALIGNMENT_LEADING;
    }
  }

  static float line_height(const TextPaint& s) noexcept {
    const float v = s.line_height.value;
    if (!(std::isfinite(v) && v > 0.0f)) return 0.0f;
    if (s.line_height.unit == NV_LENGTH_POINTS) return v;
    if (s.line_height.unit == NV_LENGTH_PERCENT) return s.font_size * v / 100.0f;
    return 0.0f;
  }

  /// Ellipsizes after `max_lines` lines: the layout box ends at that line and trims with "...".
  void clamp_lines(IDWriteTextLayout* layout, uint32_t max_lines) const {
    UINT32 count = 0u;
    (void)layout->GetLineMetrics(nullptr, 0u, &count);
    if (count <= max_lines) return;
    std::vector<DWRITE_LINE_METRICS> lines(count);
    if (FAILED(layout->GetLineMetrics(lines.data(), count, &count))) return;
    float h = 0.0f;
    for (uint32_t i = 0; i < max_lines && i < count; ++i) h += lines[i].height;
    (void)layout->SetMaxHeight(std::min(layout->GetMaxHeight(), h));
    IDWriteInlineObject* ellipsis = nullptr;
    if (SUCCEEDED(factory_->CreateEllipsisTrimmingSign(layout, &ellipsis))) {
      const DWRITE_TRIMMING trimming{DWRITE_TRIMMING_GRANULARITY_CHARACTER, 0u, 0u};
      (void)layout->SetTrimming(&trimming, ellipsis);
      ellipsis->Release();
    }
  }

  IDWriteTextFormat* format(const TextPaint& s) const {
    // Sizes are sealed finite / positive by `read_node`; bound them so the key cannot overflow.
    const float size = std::clamp(s.font_size, 1.0f, kMaxFontSize);
    std::wstring key = host::utf8_to_wstring_lossy(s.font_family);  // the authored list: resolved once per format
    key += L'|' + std::to_wstring(std::lround(size * 100.0f)) + L'|' + std::to_wstring(s.font_weight) + L'|' +
           std::to_wstring(s.font_style);
    for (const host::FontSetting& a : s.font_variations) {
      key += L'|' + std::to_wstring(a.tag_be_u32) + L':' + std::to_wstring(std::bit_cast<uint32_t>(a.value));
    }
    if (const auto it = formats_.find(key); it != formats_.end()) {
      lru_.splice(lru_.begin(), lru_, it->second.at);
      return it->second.format;
    }
    const std::wstring family = resolve_family(s.font_family);
    const DWRITE_FONT_STYLE style = s.font_style == NV_FONT_STYLE_ITALIC    ? DWRITE_FONT_STYLE_ITALIC
                                    : s.font_style == NV_FONT_STYLE_OBLIQUE ? DWRITE_FONT_STYLE_OBLIQUE
                                                                             : DWRITE_FONT_STYLE_NORMAL;
    IDWriteTextFormat* fmt = nullptr;
    if (FAILED(factory_->CreateTextFormat(family.c_str(), nullptr,
                                          static_cast<DWRITE_FONT_WEIGHT>(std::clamp<int>(s.font_weight, 1, 999)), style,
                                          DWRITE_FONT_STRETCH_NORMAL, size, locale_.c_str(), &fmt))) {
      return nullptr;
    }
    if (!s.font_variations.empty()) {
      IDWriteTextFormat3* fmt3 = nullptr;
      if (SUCCEEDED(fmt->QueryInterface(__uuidof(IDWriteTextFormat3), reinterpret_cast<void**>(&fmt3))) &&
          fmt3 != nullptr) {
        std::vector<DWRITE_FONT_AXIS_VALUE> axes;
        axes.reserve(s.font_variations.size());
        for (const host::FontSetting& a : s.font_variations) {
          const auto ch = a.tag_chars();
          axes.push_back(DWRITE_FONT_AXIS_VALUE{DWRITE_MAKE_FONT_AXIS_TAG(ch[0], ch[1], ch[2], ch[3]), a.value});
        }
        (void)fmt3->SetFontAxisValues(axes.data(), static_cast<UINT32>(axes.size()));
        fmt3->Release();
      }
    }
    (void)fmt->SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
    if (formats_.size() >= kMaxFormats) {  // evict the least recently used (layouts keep their own copy)
      const auto victim = formats_.find(lru_.back());
      victim->second.format->Release();
      formats_.erase(victim);
      lru_.pop_back();
    }
    lru_.push_front(key);
    formats_.emplace(std::move(key), Format{fmt, lru_.begin()});
    return fmt;
  }

  static constexpr float kUnbounded = 1.0e6f;  // finite: DirectWrite metrics overflow at FLT_MAX
  static constexpr float kNarrowest = 1.0f;    // min-content probe width: one cluster per line
  static constexpr float kMaxFontSize = 4096.0f;
  static constexpr size_t kMaxFormats = 64u;
  struct Format {
    IDWriteTextFormat* format = nullptr;
    std::list<std::wstring>::iterator at;
  };

  IDWriteFactory* factory_ = nullptr;
  std::wstring locale_ = L"en-us";
  mutable std::unordered_map<std::wstring, Format> formats_;  // family|size|weight|style
  mutable std::list<std::wstring> lru_;                       // most recent first
};

}  // namespace nv::win
