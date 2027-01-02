// Pango paragraph text for `NvGtkHost`: the runtime's paragraph measurer / hit-tester and the
// attributed `PangoAttrList` the labels paint with, plus scene resource lookup during a sync.
#include <nv/gtk/internal.hpp>

#include <algorithm>
#include <cmath>
#include <limits>
#include <string>
#include <vector>

namespace nv::gtk {

using gtk_internal::positive_or;

std::vector<GtkTextLines> gtk_internal::text_lines_over(const host::NodeData& node, bool /*own_label*/) {
  std::vector<GtkTextLines> out;
  const host::TextStyle& s = node.text_style;
  if (!node.paragraph.has_value() || !host::paragraph_needs_runs(*node.paragraph, s)) {
    if (s.text_decoration != 0u && (s.text_decoration_style == NV_TEXT_DECORATION_STYLE_DOTTED ||
                                    s.text_decoration_style == NV_TEXT_DECORATION_STYLE_DASHED)) {
      out.push_back(GtkTextLines{0, std::numeric_limits<int>::max(), 0.0f, 0u,
                                 host::TextLines{.lines = s.text_decoration, .style = s.text_decoration_style,
                                                 .rgba = s.color, .font_size = s.font_size}});
    }
    return out;
  }
  for (uint32_t i = 0u; i < node.paragraph->run_count; ++i) {
    const NvTextRun& run = node.paragraph->runs[i];
    if ((run.run_flags & (host::kTextRunFlagPlaceholder | NV_TEXT_RUN_FLAG_HIDDEN)) != 0u) continue;
    host::TextLines lines = host::TextLines::of(run);
    lines.lines = custom_lines_for(run);
    if (lines.lines == 0u || (lines.rgba >> 24u) == 0u) continue;
    const uint32_t bg = (lines.lines & host::kLinesBehindText) != 0u ? run.background : 0u;
    out.push_back(GtkTextLines{static_cast<int>(run.text_off), static_cast<int>(run.text_off + run.text_len),
                               run.baseline_shift, bg, lines});
  }
  return out;
}

static double placeholder_ascent(double ph, uint8_t vertical_align) noexcept {
  switch (vertical_align) {
    case 2u: return ph * 0.65;
    case 3u: case 4u: case 7u: return ph * 0.80;
    case 1u: case 5u: case 6u: return ph * 0.85;
    default: return ph;
  }
}

std::span<const uint8_t> NvGtkHost::scene_resource(uint32_t id, host::Key64 kind) const noexcept {
  return host::scene_resource_bytes(scene_, id, kind);
}

void NvGtkHost::measure_trampoline(void* ctx, const NvTextParagraphView* para, float max_width,
                                    float* out_width, float* out_height) {
  if (para == nullptr) return;
  const NvIntrinsicSize size = static_cast<const NvGtkHost*>(ctx)->measure_paragraph(*para, max_width);
  *out_width = size.width;
  *out_height = size.height;
}

uint32_t NvGtkHost::hit_test_trampoline(void* ctx, const NvTextParagraphView* para, float box_width, float x,
                                         float y) {
  if (para == nullptr) return 0u;
  return static_cast<const NvGtkHost*>(ctx)->hit_test_paragraph(*para, box_width, x, y);
}

void NvGtkHost::layout_placeholders_trampoline(void* ctx, const NvTextParagraphView* para, float max_width,
                                               NvPlaceholderLayout* out_places, uint32_t out_cap,
                                               uint32_t* out_count, float* out_width, float* out_height) {
  if (para == nullptr) return;
  static_cast<const NvGtkHost*>(ctx)->layout_paragraph_placeholders(
      *para, max_width, out_places, out_cap, out_count, out_width, out_height);
}

PangoAttrList* NvGtkHost::build_paragraph_attrs(PangoContext* ctx, const NvTextParagraphView& para,
                                                 bool for_paint) const {
  const PangoFontDescription* base = ctx != nullptr ? pango_context_get_font_description(ctx) : nullptr;
  const auto make_desc = [&](const NvTextRun& run) {
    PangoFontDescription* d =
        base != nullptr ? pango_font_description_copy(base) : pango_font_description_from_string("Sans");
    const float fs = positive_or(run.font_size, 16.0f);
    pango_font_description_set_absolute_size(d, static_cast<double>(fs) * PANGO_SCALE);
    pango_font_description_set_weight(d, static_cast<PangoWeight>(std::clamp<int>(run.font_weight, 100, 1000)));
    pango_font_description_set_style(d, run.font_style == NV_FONT_STYLE_ITALIC    ? PANGO_STYLE_ITALIC
                                        : run.font_style == NV_FONT_STYLE_OBLIQUE ? PANGO_STYLE_OBLIQUE
                                                                                   : PANGO_STYLE_NORMAL);
    const std::string_view fam_sv = host::run_font_family_view(para, run);
    if (const std::string family = gtk_internal::font_family_list(fam_sv); !family.empty()) {
      pango_font_description_set_family(d, family.c_str());
    }
    if (const std::string pango_vars = host::format_font_variations_pango(host::run_variations(para, run));
        !pango_vars.empty()) {
      pango_font_description_set_variations(d, pango_vars.c_str());
    }
    return d;
  };
  const auto pango_channel = [](uint32_t c) -> guint16 { return static_cast<guint16>(c * 257u); };

  PangoAttrList* attrs = pango_attr_list_new();
  const uint32_t run_count = para.runs != nullptr ? para.run_count : 0u;
  bool any_shift = false;
  bool any_explicit_lh = false;
  for (uint32_t i = 0u; i < run_count; ++i) {
    const NvTextRun& run = para.runs[i];
    if (run.text_len == 0u ||
        static_cast<size_t>(run.text_off) + static_cast<size_t>(run.text_len) > static_cast<size_t>(para.text.len)) {
      continue;
    }
    const guint start = run.text_off;
    const guint end = run.text_off + run.text_len;
    if ((run.run_flags & host::kTextRunFlagPlaceholder) != 0u) {
      const double pw = (std::isfinite(run.font_size) && run.font_size > 0.0f) ? static_cast<double>(run.font_size) : 0.0;
      const double ph = (std::isfinite(run.line_height) && run.line_height > 0.0f) ? static_cast<double>(run.line_height) : 0.0;
      const double asc = placeholder_ascent(ph, run.line_height_unit);
      const PangoRectangle ink{0, 0, 0, 0};
      const PangoRectangle logical{
          0, -static_cast<int>(std::lround(asc * PANGO_SCALE)),
          static_cast<int>(std::lround(pw * PANGO_SCALE)),
          static_cast<int>(std::lround(ph * PANGO_SCALE)),
      };
      PangoAttribute* shape_attr = pango_attr_shape_new(&ink, &logical);
      shape_attr->start_index = start;
      shape_attr->end_index = end;
      pango_attr_list_insert(attrs, shape_attr);
      continue;
    }
    const float fs = positive_or(run.font_size, 16.0f);
    if (for_paint || i > 0u) {
      PangoFontDescription* rd = make_desc(run);
      PangoAttribute* fd_attr = pango_attr_font_desc_new(rd);
      fd_attr->start_index = start;
      fd_attr->end_index = end;
      pango_attr_list_insert(attrs, fd_attr);
      pango_font_description_free(rd);
    }
    if (const double lh = host::line_height_points(run.line_height_unit, run.line_height, fs); lh > 0.0) {
      any_explicit_lh = true;
      PangoAttribute* lh_attr = pango_attr_line_height_new_absolute(
          static_cast<int>(std::min(lh * PANGO_SCALE, static_cast<double>(std::numeric_limits<int>::max()))));
      lh_attr->start_index = start;
      lh_attr->end_index = end;
      pango_attr_list_insert(attrs, lh_attr);
    }
    // OpenType features (`pango_attr_font_features_new` takes CSS `font-feature-settings` syntax).
    if (const auto features = host::run_features(para, run); !features.empty()) {
      PangoAttribute* ff_attr = pango_attr_font_features_new(host::format_font_settings_css(features).c_str());
      ff_attr->start_index = start;
      ff_attr->end_index = end;
      pango_attr_list_insert(attrs, ff_attr);
    }
    // Baseline shift is paint-only: omitted during measurement so raised superscripts never
    // inflate line height, and paired with pinned unshifted line height on paint.
    if (run.baseline_shift != 0.0f && std::isfinite(run.baseline_shift)) {
      any_shift = true;
      if (for_paint) {
        PangoAttribute* rise_attr = pango_attr_rise_new(
            static_cast<int>(std::clamp(static_cast<double>(run.baseline_shift) * PANGO_SCALE, -1e6, 1e6)));
        rise_attr->start_index = start;
        rise_attr->end_index = end;
        pango_attr_list_insert(attrs, rise_attr);
      }
    }
    if (run.letter_spacing != 0.0f && std::isfinite(run.letter_spacing)) {
      PangoAttribute* ls_attr = pango_attr_letter_spacing_new(static_cast<int>(
          std::clamp(static_cast<double>(run.letter_spacing) * PANGO_SCALE, -1e6, 1e6)));
      ls_attr->start_index = start;
      ls_attr->end_index = end;
      pango_attr_list_insert(attrs, ls_attr);
    }
    if (for_paint) {
      const bool hidden = (run.run_flags & NV_TEXT_RUN_FLAG_HIDDEN) != 0u;
      const uint32_t fg = hidden ? 0u : run.color;
      PangoAttribute* fg_attr = pango_attr_foreground_new(
          pango_channel(fg & 0xFFu), pango_channel((fg >> 8u) & 0xFFu), pango_channel((fg >> 16u) & 0xFFu));
      fg_attr->start_index = start;
      fg_attr->end_index = end;
      pango_attr_list_insert(attrs, fg_attr);
      const uint32_t fg_a = (fg >> 24u) & 0xFFu;
      if (hidden || fg_a < 255u) {
        // Pango foreground alpha is 1..65535 (0 is treated as opaque by Pango <1.50; 1 is invisible).
        PangoAttribute* fa_attr = pango_attr_foreground_alpha_new(hidden ? guint16{1} : std::max<guint16>(1, pango_channel(fg_a)));
        fa_attr->start_index = start;
        fa_attr->end_index = end;
        pango_attr_list_insert(attrs, fa_attr);
      }
      const uint8_t custom = hidden ? uint8_t{0} : gtk_internal::custom_lines_for(run);
      const uint32_t line_rgba = hidden ? 0u : host::TextLines::of(run).rgba;
      const bool own_bg = !hidden && (run.background >> 24u) != 0u &&
                          (custom & host::kLinesBehindText) != 0u && (line_rgba >> 24u) != 0u;
      if (!hidden && (run.background >> 24u) != 0u && !own_bg) {
        const uint32_t bg = run.background;
        PangoAttribute* bg_attr = pango_attr_background_new(
            pango_channel(bg & 0xFFu), pango_channel((bg >> 8u) & 0xFFu), pango_channel((bg >> 16u) & 0xFFu));
        bg_attr->start_index = start;
        bg_attr->end_index = end;
        pango_attr_list_insert(attrs, bg_attr);
        const uint32_t bg_a = (bg >> 24u) & 0xFFu;
        if (bg_a < 255u) {
          PangoAttribute* ba_attr = pango_attr_background_alpha_new(std::max<guint16>(1, pango_channel(bg_a)));
          ba_attr->start_index = start;
          ba_attr->end_index = end;
          pango_attr_list_insert(attrs, ba_attr);
        }
      }
      const uint8_t pango_lines = hidden ? uint8_t{0} : static_cast<uint8_t>(run.text_decoration & ~custom);
      if ((pango_lines & NV_TEXT_DECORATION_UNDERLINE) != 0u) {
        const PangoUnderline pango_ul = run.text_decoration_style == NV_TEXT_DECORATION_STYLE_DOUBLE ? PANGO_UNDERLINE_DOUBLE
                                        : run.text_decoration_style == NV_TEXT_DECORATION_STYLE_WAVY ? PANGO_UNDERLINE_ERROR
                                                                                                     : PANGO_UNDERLINE_SINGLE;
        PangoAttribute* ul = pango_attr_underline_new(pango_ul);
        ul->start_index = start;
        ul->end_index = end;
        pango_attr_list_insert(attrs, ul);
      }
      if ((pango_lines & NV_TEXT_DECORATION_LINE_THROUGH) != 0u) {
        PangoAttribute* st = pango_attr_strikethrough_new(TRUE);
        st->start_index = start;
        st->end_index = end;
        pango_attr_list_insert(attrs, st);
      }
    }
  }
  if (for_paint && any_shift && !any_explicit_lh && ctx != nullptr && run_count > 0u) {
    // Pin natural line height on non-placeholder text runs only so taller inline widget
    // `PangoAttrShape` boxes keep their full height on lines where widgets and superscripts coexist.
    uint32_t first_idx = 0u;
    while (first_idx < run_count && (para.runs[first_idx].run_flags & host::kTextRunFlagPlaceholder) != 0u) ++first_idx;
    if (first_idx < run_count) {
      PangoFontDescription* bd = make_desc(para.runs[first_idx]);
      if (PangoFontMetrics* fm = pango_context_get_metrics(ctx, bd, nullptr)) {
        const int natural_h = pango_font_metrics_get_height(fm);
        const int fallback_h = pango_font_metrics_get_ascent(fm) + pango_font_metrics_get_descent(fm);
        const int h = natural_h > 0 ? natural_h : fallback_h;
        if (h > 0) {
          for (uint32_t i = 0u; i < run_count; ++i) {
            const NvTextRun& r = para.runs[i];
            if ((r.run_flags & host::kTextRunFlagPlaceholder) != 0u || r.text_len == 0u ||
                static_cast<size_t>(r.text_off) + static_cast<size_t>(r.text_len) > static_cast<size_t>(para.text.len)) {
              continue;
            }
            PangoAttribute* pin = pango_attr_line_height_new_absolute(h);
            pin->start_index = r.text_off;
            pin->end_index = r.text_off + r.text_len;
            pango_attr_list_insert(attrs, pin);
          }
        }
        pango_font_metrics_unref(fm);
      }
      pango_font_description_free(bd);
    }
  }
  return attrs;
}

bool NvGtkHost::configure_measure_layout(const NvTextParagraphView& para, float max_width) const {
  const std::string_view text = host::str_view(para.text);
  if (text.empty()) return false;
  if (measure_layout_ == nullptr) measure_layout_ = gtk_widget_create_pango_layout(root_widget_, nullptr);
  PangoLayout* layout = measure_layout_;
  PangoContext* ctx = pango_layout_get_context(layout);
  const PangoFontDescription* base = ctx != nullptr ? pango_context_get_font_description(ctx) : nullptr;
  const NvTextRun fallback_run = host::make_text_run(0u, static_cast<uint32_t>(text.size()), 16.0f, 400u);
  const NvTextRun* first_ptr = &fallback_run;
  if (para.run_count > 0u && para.runs != nullptr) {
    for (uint32_t i = 0u; i < para.run_count; ++i) {
      if ((para.runs[i].run_flags & host::kTextRunFlagPlaceholder) == 0u) { first_ptr = &para.runs[i]; break; }
    }
  }
  const NvTextRun& first = *first_ptr;
  PangoFontDescription* root_desc =
      base != nullptr ? pango_font_description_copy(base) : pango_font_description_from_string("Sans");
  pango_font_description_set_absolute_size(root_desc, static_cast<double>(positive_or(first.font_size, 16.0f)) * PANGO_SCALE);
  pango_font_description_set_weight(root_desc, static_cast<PangoWeight>(std::clamp<int>(first.font_weight, 100, 1000)));
  pango_font_description_set_style(root_desc, first.font_style == NV_FONT_STYLE_ITALIC    ? PANGO_STYLE_ITALIC
                                              : first.font_style == NV_FONT_STYLE_OBLIQUE ? PANGO_STYLE_OBLIQUE
                                                                                           : PANGO_STYLE_NORMAL);
  if (const std::string family = gtk_internal::font_family_list(host::run_font_family_view(para, first)); !family.empty()) {
    pango_font_description_set_family(root_desc, family.c_str());
  }
  if (const std::string first_vars = host::format_font_variations_pango(host::run_variations(para, first));
      !first_vars.empty()) {
    pango_font_description_set_variations(root_desc, first_vars.c_str());
  }
  pango_layout_set_font_description(layout, root_desc);
  pango_font_description_free(root_desc);

  PangoAttrList* attrs = build_paragraph_attrs(ctx, para, false);
  pango_layout_set_attributes(layout, attrs);
  pango_attr_list_unref(attrs);
  pango_layout_set_text(layout, text.data(),
                        static_cast<int>(std::min<size_t>(text.size(), std::numeric_limits<int>::max())));

  // Wrapping, lines, and ellipsizing mirror `gtk_label_set_wrap` / `_lines` / `_ellipsize`.
  // `max_width == 0` (min-content) yields the longest unbreakable run of the wrap mode.
  const host::TextWrap wrap = host::text_wrap(para.white_space, para.word_break, para.overflow_wrap);
  const bool wraps = wrap != host::TextWrap::None && std::isfinite(max_width) && max_width >= 0.0f;
  pango_layout_set_width(layout, wraps ? static_cast<int>(std::min(static_cast<double>(max_width) * PANGO_SCALE,
                                                                   static_cast<double>(std::numeric_limits<int>::max())))
                                       : -1);
  pango_layout_set_wrap(layout, gtk_internal::pango_wrap(max_width == 0.0f ? host::min_content_wrap(wrap) : wrap));
  const bool limited = para.max_lines > 0u;
  pango_layout_set_ellipsize(layout, limited ? PANGO_ELLIPSIZE_END : PANGO_ELLIPSIZE_NONE);
  pango_layout_set_height(
      layout, limited ? -static_cast<int>(std::min<uint32_t>(para.max_lines, std::numeric_limits<int>::max())) : -1);
  const bool rtl = para.base_direction == NV_BASE_DIR_RTL;
  if (ctx != nullptr) {
    pango_context_set_base_dir(ctx, rtl ? PANGO_DIRECTION_RTL
                                        : para.base_direction == NV_BASE_DIR_LTR ? PANGO_DIRECTION_LTR
                                                                                 : PANGO_DIRECTION_NEUTRAL);
  }
  pango_layout_set_auto_dir(layout, para.base_direction == NV_BASE_DIR_AUTO ? TRUE : FALSE);
  const PangoAlignment align =
      para.text_align == NV_TEXT_ALIGN_CENTER ? PANGO_ALIGN_CENTER
      : (para.text_align == NV_TEXT_ALIGN_RIGHT || (para.text_align == NV_TEXT_ALIGN_END && !rtl) ||
         (para.text_align == NV_TEXT_ALIGN_START && rtl))
          ? PANGO_ALIGN_RIGHT
          : PANGO_ALIGN_LEFT;
  pango_layout_set_alignment(layout, align);
  pango_layout_set_justify(layout, para.text_align == NV_TEXT_ALIGN_JUSTIFY ? TRUE : FALSE);
  return true;
}

NvIntrinsicSize NvGtkHost::measure_paragraph(const NvTextParagraphView& para, float max_width) const {
  if (!configure_measure_layout(para, max_width)) return NvIntrinsicSize{0.0f, 0.0f};
  PangoRectangle logical{};
  pango_layout_get_pixel_extents(measure_layout_, nullptr, &logical);
  return NvIntrinsicSize{static_cast<float>(std::max(0, logical.width)), static_cast<float>(std::max(0, logical.height))};
}

void NvGtkHost::layout_paragraph_placeholders(const NvTextParagraphView& para, float max_width,
                                              NvPlaceholderLayout* out_places, uint32_t out_cap,
                                              uint32_t* out_count, float* out_width, float* out_height) const {
  if (out_count != nullptr) *out_count = 0u;
  if (out_width != nullptr) *out_width = 0.0f;
  if (out_height != nullptr) *out_height = 0.0f;
  if (!configure_measure_layout(para, max_width)) return;
  PangoRectangle logical{};
  pango_layout_get_pixel_extents(measure_layout_, nullptr, &logical);
  if (out_width != nullptr) *out_width = static_cast<float>(std::max(0, logical.width));
  if (out_height != nullptr) *out_height = static_cast<float>(std::max(0, logical.height));
  if (para.runs == nullptr || out_places == nullptr || out_cap == 0u) return;
  std::vector<int> line_baselines;
  if (PangoLayoutIter* iter = pango_layout_get_iter(measure_layout_)) {
    do {
      line_baselines.push_back(pango_layout_iter_get_baseline(iter));
    } while (pango_layout_iter_next_line(iter));
    pango_layout_iter_free(iter);
  }
  uint32_t written = 0u;
  for (uint32_t i = 0u; i < para.run_count && written < out_cap; ++i) {
    const NvTextRun& run = para.runs[i];
    if ((run.run_flags & host::kTextRunFlagPlaceholder) == 0u) continue;
    if (run.text_off >= para.text.len) continue;
    const int idx = static_cast<int>(run.text_off);
    PangoRectangle pos{};
    pango_layout_index_to_pos(measure_layout_, idx, &pos);
    const float pw = (std::isfinite(run.font_size) && run.font_size > 0.0f) ? run.font_size : 0.0f;
    const float ph = (std::isfinite(run.line_height) && run.line_height > 0.0f) ? run.line_height : 0.0f;
    const double raw_x = pos.width < 0 ? static_cast<double>(pos.x + pos.width) : static_cast<double>(pos.x);
    int line_idx = -1;
    pango_layout_index_to_line_x(measure_layout_, idx, FALSE, &line_idx, nullptr);
    const double top_pango = (line_idx >= 0 && static_cast<size_t>(line_idx) < line_baselines.size())
                                 ? static_cast<double>(line_baselines[static_cast<size_t>(line_idx)]) -
                                       placeholder_ascent(static_cast<double>(ph), run.line_height_unit) * PANGO_SCALE
                                 : static_cast<double>(pos.y);
    out_places[written++] = NvPlaceholderLayout{
        run.node_id,
        static_cast<float>(raw_x / PANGO_SCALE),
        static_cast<float>(top_pango / PANGO_SCALE),
        pw,
        ph,
    };
  }
  if (out_count != nullptr) *out_count = written;
}

uint32_t NvGtkHost::hit_test_paragraph(const NvTextParagraphView& para, float box_width, float x, float y) const {
  if (para.runs == nullptr || para.run_count == 0u || !std::isfinite(x) || !std::isfinite(y) || x < 0.0f || y < 0.0f) {
    return 0u;
  }
  const float width = std::isfinite(box_width) && box_width > 0.0f ? box_width : std::numeric_limits<float>::infinity();
  if (!configure_measure_layout(para, width)) return 0u;
  int byte_idx = 0;
  int trailing = 0;
  if (!pango_layout_xy_to_index(measure_layout_, static_cast<int>(std::floor(x * PANGO_SCALE)),
                                static_cast<int>(std::floor(y * PANGO_SCALE)), &byte_idx, &trailing)) {
    return 0u;  // outside ink / trailing whitespace
  }
  if (byte_idx < 0) return 0u;
  const uint32_t off = static_cast<uint32_t>(byte_idx);
  for (uint32_t i = 0u; i < para.run_count; ++i) {
    const NvTextRun& run = para.runs[i];
    if (off >= run.text_off && off < run.text_off + run.text_len) {
      return (run.run_flags & NV_TEXT_RUN_FLAG_HIDDEN) != 0u ? 0u : run.node_id;
    }
  }
  return 0u;
}

}  // namespace nv::gtk
