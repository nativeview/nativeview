// Pango paragraph text for `NvGtkHost`: the runtime's paragraph measurer / hit-tester and the
// attributed `PangoAttrList` the labels paint with, plus scene resource lookup during a sync.
#include <nv/gtk/internal.hpp>

#include <algorithm>
#include <cmath>
#include <limits>
#include <string>

namespace nv::gtk {

using gtk_internal::positive_or;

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
  for (uint32_t i = 0u; i < run_count; ++i) {
    const NvTextRun& run = para.runs[i];
    const guint start = run.text_off;
    const guint end = run.text_off + run.text_len;
    if (end > para.text.len || run.text_len == 0u) continue;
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
      PangoAttribute* lh_attr = pango_attr_line_height_new_absolute(
          static_cast<int>(std::min(lh * PANGO_SCALE, static_cast<double>(std::numeric_limits<int>::max()))));
      lh_attr->start_index = start;
      lh_attr->end_index = end;
      pango_attr_list_insert(attrs, lh_attr);
    }
    // OpenType features (`pango_attr_font_features_new` takes CSS `font-feature-settings` syntax)
    // and core's superscript / subscript baseline shift shape measurement and paint alike.
    if (const auto features = host::run_features(para, run); !features.empty()) {
      PangoAttribute* ff_attr = pango_attr_font_features_new(host::format_font_settings_css(features).c_str());
      ff_attr->start_index = start;
      ff_attr->end_index = end;
      pango_attr_list_insert(attrs, ff_attr);
    }
    if (run.baseline_shift != 0.0f && std::isfinite(run.baseline_shift)) {
      PangoAttribute* rise_attr = pango_attr_rise_new(
          static_cast<int>(std::clamp(static_cast<double>(run.baseline_shift) * PANGO_SCALE, -1e6, 1e6)));
      rise_attr->start_index = start;
      rise_attr->end_index = end;
      pango_attr_list_insert(attrs, rise_attr);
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
      if (!hidden && (run.background >> 24u) != 0u) {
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
      if ((run.text_decoration & NV_TEXT_DECORATION_UNDERLINE) != 0u) {
        const PangoUnderline pango_ul = run.text_decoration_style == NV_TEXT_DECORATION_STYLE_DOUBLE ? PANGO_UNDERLINE_DOUBLE
                                        : run.text_decoration_style == NV_TEXT_DECORATION_STYLE_WAVY ? PANGO_UNDERLINE_ERROR
                                                                                                     : PANGO_UNDERLINE_SINGLE;
        PangoAttribute* ul = pango_attr_underline_new(pango_ul);
        ul->start_index = start;
        ul->end_index = end;
        pango_attr_list_insert(attrs, ul);
      }
      if ((run.text_decoration & NV_TEXT_DECORATION_LINE_THROUGH) != 0u) {
        PangoAttribute* st = pango_attr_strikethrough_new(TRUE);
        st->start_index = start;
        st->end_index = end;
        pango_attr_list_insert(attrs, st);
      }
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
  const NvTextRun& first = (para.run_count > 0u && para.runs != nullptr) ? para.runs[0] : fallback_run;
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
  pango_layout_set_alignment(layout, para.text_align == NV_TEXT_ALIGN_CENTER ? PANGO_ALIGN_CENTER
                                     : (para.text_align == NV_TEXT_ALIGN_RIGHT || para.text_align == NV_TEXT_ALIGN_END)
                                         ? PANGO_ALIGN_RIGHT
                                         : PANGO_ALIGN_LEFT);
  pango_layout_set_justify(layout, para.text_align == NV_TEXT_ALIGN_JUSTIFY ? TRUE : FALSE);
  return true;
}

NvIntrinsicSize NvGtkHost::measure_paragraph(const NvTextParagraphView& para, float max_width) const {
  if (!configure_measure_layout(para, max_width)) return NvIntrinsicSize{0.0f, 0.0f};
  PangoRectangle logical{};
  pango_layout_get_pixel_extents(measure_layout_, nullptr, &logical);
  return NvIntrinsicSize{static_cast<float>(std::max(0, logical.width)), static_cast<float>(std::max(0, logical.height))};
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
