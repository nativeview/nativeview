#include <nv/gtk/internal.hpp>

#include <nv/host/box_shape.hpp>
#include <nv/host/font_family.hpp>

#include <algorithm>
#include <cmath>
#include <cstdio>
#include <string>

namespace nv::gtk {

namespace gtk_internal {

void append_css_float(std::string& out, double value) {
  if (!std::isfinite(value)) { out.push_back('0'); return; }
  char buf[G_ASCII_DTOSTR_BUF_SIZE];
  g_ascii_formatd(buf, sizeof(buf), "%.4f", value);
  std::string_view sv(buf);
  if (sv.find('.') != std::string_view::npos) {
    while (!sv.empty() && sv.back() == '0') sv.remove_suffix(1u);
    if (!sv.empty() && sv.back() == '.') sv.remove_suffix(1u);
  }
  if (sv.empty() || sv == "-0") out.push_back('0');
  else out.append(sv);
}

void append_css_rgba(std::string& out, uint32_t rgba) {
  char buf[32];
  const int n = std::snprintf(buf, sizeof(buf), "rgba(%u, %u, %u, ", (rgba >> 0u) & 0xFFu,
                              (rgba >> 8u) & 0xFFu, (rgba >> 16u) & 0xFFu);
  if (n > 0) out.append(buf, static_cast<size_t>(n));
  append_css_float(out, static_cast<double>((rgba >> 24u) & 0xFFu) / 255.0);
  out.push_back(')');
}

void append_css_background_fill(std::string& out, const std::optional<host::BackgroundFill>& fill,
                                uint32_t fallback_rgba) {
  if (fill) {
    if (fill->kind == host::BackgroundFill::Kind::WideSolid) {
      if (!fill->wide_solid.is_visible()) { out += "transparent"; return; }
#if GTK_CHECK_VERSION(4, 16, 0)
      const host::WideColor css_col =
          fill->wide_solid.space == host::ColorSpace::LinearDisplayP3
              ? host::wide_color_to_space(fill->wide_solid, host::ColorSpace::DisplayP3)
              : fill->wide_solid;
      out += host::wide_color_to_css_color4(css_col);
#else
      append_css_rgba(out, host::wide_color_to_srgb_gamut_mapped_rgba(fill->wide_solid));
#endif
      return;
    }
    if (fill->kind == host::BackgroundFill::Kind::Solid) {
      if (fill->solid_rgba != 0u) append_css_rgba(out, fill->solid_rgba);
      else out += "transparent";
      return;
    }
  }
  if (fallback_rgba != 0u) append_css_rgba(out, fallback_rgba);
  else out += "transparent";
}

std::string css_float(double value) {
  std::string out;
  append_css_float(out, value);
  return out;
}

namespace {

/// Longest `font-family` name emitted into CSS (real family names are far shorter).
constexpr size_t kMaxFontFamily = 256u;

/// Visits each authored family made safe for a CSS string and Pango, with its generic (`None`
/// when quoted or not a generic). A family Pango cannot name (a quoted `"Foo, Bar"`: Pango
/// splits families on `,`) is skipped rather than split into two wrong names.
template <class Visit>
void for_each_safe_family(std::string_view authored, Visit&& visit) {
  host::for_each_font_family(authored.substr(0u, kMaxFontFamily), [&](std::string_view name, bool quoted) {
    if (name.find(',') != std::string_view::npos) return true;
    std::string entry(name);
    // Inside a CSS string: drop anything that could end it or the block, and control bytes.
    std::erase_if(entry, [](char c) {
      const auto u = static_cast<unsigned char>(c);
      return u < 0x20u || u == 0x7Fu || c == '"' || c == '\\' || c == '{' || c == '}' || c == ';';
    });
    if (!entry.empty()) visit(entry, quoted ? host::GenericFamily::None : host::generic_font_family(name));
    return true;
  });
}

}  // namespace

std::string font_family_list(std::string_view authored) {
  // Pango splits a family on `,` but does not trim (`"A, monospace"` misses `monospace` on the
  // CoreText font map), so the entries are joined back with a bare `,`.
  std::string out;
  for_each_safe_family(authored, [&out](const std::string& entry, host::GenericFamily generic) {
    if (!out.empty()) out += ',';
    out += generic != host::GenericFamily::None ? std::string(host::generic_font_keyword(generic)) : entry;
  });
  return out;
}

std::string font_family_css(std::string_view authored) {
  std::string out;
  for_each_safe_family(authored, [&out](const std::string& entry, host::GenericFamily generic) {
    if (!out.empty()) out += ", ";
    if (generic != host::GenericFamily::None) {
      out += host::generic_font_keyword(generic);
    } else {
      out += '"' + entry + '"';
    }
  });
  return out;
}

PangoWrapMode pango_wrap(host::TextWrap wrap) noexcept {
  switch (wrap) {
    case host::TextWrap::BreakAll: return PANGO_WRAP_CHAR;
    case host::TextWrap::BreakWord:
    case host::TextWrap::Anywhere: return PANGO_WRAP_WORD_CHAR;
    case host::TextWrap::None:
    case host::TextWrap::Word: break;
  }
  return PANGO_WRAP_WORD;
}

std::string css_rgba(uint32_t rgba) {
  std::string out;
  append_css_rgba(out, rgba);
  return out;
}

std::string css_background_fill(const std::optional<host::BackgroundFill>& fill, uint32_t fallback_rgba) {
  std::string out;
  append_css_background_fill(out, fill, fallback_rgba);
  return out;
}

const char* cursor_name(uint8_t cursor) noexcept {
  static constexpr const char* kNames[] = {
      nullptr, "default", "pointer", "text", "grab", "grabbing", "not-allowed", "col-resize",
      "row-resize", "move", "crosshair", "progress", "wait", "copy", "alias",
  };
  static_assert(NV_CURSOR_KIND_DEFAULT == 1 && NV_CURSOR_KIND_ALIAS == 14);
  return cursor < std::size(kNames) ? kNames[cursor] : nullptr;
}

static void append_css_gradient_stops(std::string& out, const host::BackgroundFill& fill) {
  for (size_t i = 0u; i < fill.stops.size(); ++i) {
    if (i != 0u) out += ", ";
    append_css_rgba(out, fill.stops[i].color);
    out.push_back(' ');
    append_css_float(out, static_cast<double>(std::clamp(fill.stops[i].offset, 0.0f, 1.0f)) * 100.0);
    out.push_back('%');
  }
}

static const char* css_border_style_name(uint8_t s) noexcept {
  switch (s) {
    case NV_BORDER_STYLE_DASHED: return "dashed";
    case NV_BORDER_STYLE_DOTTED: return "dotted";
    case NV_BORDER_STYLE_DOUBLE: return "double";
    case NV_BORDER_STYLE_NONE: return "none";
    default: return "solid";
  }
}

void build_css_rule_into(std::string& d, std::string_view selector, const host::NodeData& node, WidgetKind kind,
                         std::span<const host::BoxShadow> shadows, const host::ResolvedBoxBorders& borders,
                         const std::optional<host::BackgroundFill>& bg_fill,
                         std::span<const host::FontSetting> font_variations,
                         std::span<const host::FontSetting> font_features, bool has_border_shape,
                         bool text_inset, bool defer_label_bg) {
  const host::VisualStyle& v = node.visual;
  d.clear();
  if (d.capacity() < 320u) d.reserve(320u);
  d.push_back('.');
  d.append(selector);
  // GTK4's CSS parser supports linear-gradient and radial-gradient, NOT conic-gradient; conic
  // fills and shaped/squircle backgrounds are painted natively in `ClipFade.cpp` via GSK.
#if NV_GTK_CHECK_VERSION(4, 14, 0)
  const bool gsk_squircle =
      !has_border_shape && v.corner_curve == NV_CORNER_CURVE_CONTINUOUS && std::isfinite(v.border_radius) &&
      v.border_radius > 0.0f;
#else
  const bool gsk_squircle = false;
#endif
  const bool custom_bg = has_border_shape || gsk_squircle;
  const bool has_stripe = borders.has_visible_stripe();
  const bool has_conic = bg_fill.has_value() && bg_fill->stops.size() >= 2u &&
                         bg_fill->kind == host::BackgroundFill::Kind::Conic;
  const bool has_css_grad = !custom_bg && !defer_label_bg && !has_stripe && bg_fill.has_value() && bg_fill->stops.size() >= 2u &&
                            (bg_fill->kind == host::BackgroundFill::Kind::Linear ||
                             bg_fill->kind == host::BackgroundFill::Kind::Radial);
  d += " {\n  background-color: ";
  if (custom_bg || defer_label_bg || has_css_grad || has_conic || has_stripe) d += "transparent";
  else append_css_background_fill(d, bg_fill, v.background);
  d += ";\n  background-image: ";
  if (has_css_grad) {
    if (bg_fill->kind == host::BackgroundFill::Kind::Radial) {
      const double r_pct = std::max(0.0, static_cast<double>(bg_fill->radius)) * 50.0;
      d += "radial-gradient("; append_css_float(d, r_pct); d += "% "; append_css_float(d, r_pct);
      d += "% at "; append_css_float(d, static_cast<double>(bg_fill->center_x) * 100.0);
      d += "% "; append_css_float(d, static_cast<double>(bg_fill->center_y) * 100.0);
      d += "%, "; append_css_gradient_stops(d, *bg_fill); d.push_back(')');
    } else {
      d += "linear-gradient("; append_css_float(d, static_cast<double>(bg_fill->angle_deg));
      d += "deg, "; append_css_gradient_stops(d, *bg_fill); d.push_back(')');
    }
  } else {
    d += "none";
  }
  d += ";\n";
  if (!custom_bg && std::isfinite(v.border_radius) && v.border_radius > 0.0f) {
    d += "  border-radius: "; append_css_float(d, v.border_radius); d += "px;\n";
  }
  const auto side_bw = [&](size_t i) noexcept {
    return (borders.has_visible_border() && borders.side_present(i)) ? borders.sides[i].width : 0.0f;
  };
  if (text_inset) {
    const auto append_inset = [&](float v_, float bw) {
      append_css_float(d, std::max(0.0f, std::isfinite(v_) ? v_ - bw : 0.0f)); d += "px";
    };
    const NvLayoutRect& c = node.content;
    d += "  padding: "; append_inset(c.y, side_bw(0u)); d.push_back(' ');
    append_inset(node.rect.width - c.x - c.width, side_bw(1u)); d.push_back(' ');
    append_inset(node.rect.height - c.y - c.height, side_bw(2u)); d.push_back(' ');
    append_inset(c.x, side_bw(3u)); d += ";\n";
  }
  const bool custom_border = custom_bg || (borders.has_dash && borders.has_visible_border()) ||
                             (v.border_radius > 0.0f && borders.has_any_flat_clipped_side()) || has_stripe;
  if (borders.has_visible_border()) {
    if (borders.is_uniform_border()) {
      const host::ResolvedSideBorder& s0 = borders.sides[0];
      d += "  border: "; append_css_float(d, s0.visible() ? s0.width : 0.0f); d += "px ";
      d += custom_border ? "solid" : css_border_style_name(s0.style); d.push_back(' ');
      if (custom_border || !s0.visible()) d += "transparent"; else append_css_rgba(d, s0.color);
      d += ";\n";
    } else {
      static constexpr const char* kSides[4] = {"border-top", "border-right", "border-bottom", "border-left"};
      for (size_t i = 0u; i < 4u; ++i) {
        const host::ResolvedSideBorder& s = borders.sides[i];
        d += "  "; d += kSides[i]; d += ": ";
        if (borders.side_present(i)) {
          append_css_float(d, s.width); d += "px ";
          if (custom_border || !s.visible()) { d += "solid transparent;\n"; }
          else { d += css_border_style_name(s.style); d.push_back(' '); append_css_rgba(d, s.color); d += ";\n"; }
        } else { d += "0px none transparent;\n"; }
      }
    }
  } else if (kind != WidgetKind::NativeComponent) {
    d += "  border: 0px none transparent;\n";
  }
  if (!custom_bg && v.outline_style != NV_BORDER_STYLE_NONE && std::isfinite(v.outline_width) &&
      v.outline_width > 0.0f && (v.outline_color >> 24u) != 0u) {
    d += "  outline: "; append_css_float(d, v.outline_width); d += "px ";
    d += css_border_style_name(v.outline_style); d.push_back(' '); append_css_rgba(d, v.outline_color);
    d += ";\n  outline-offset: "; append_css_float(d, std::isfinite(v.outline_offset) ? v.outline_offset : 0.0f);
    d += "px;\n";
  } else if (kind != WidgetKind::NativeComponent) {
    d += "  outline: 0px none transparent;\n  outline-offset: 0px;\n";
  }
  const bool css_ring = !custom_bg && borders.has_visible_ring();
  const bool css_shadows = !custom_bg && !shadows.empty();
  if (css_ring || css_shadows) {
    d += "  box-shadow: ";
    bool first = true;
    auto push_ring = [&](bool inset, float spread, uint32_t rgba) {
      if (!first) d += ", ";
      first = false;
      if (inset) d += "inset ";
      d += "0px 0px 0px "; append_css_float(d, spread); d += "px "; append_css_rgba(d, rgba);
    };
    if (css_ring) {
      const host::ResolvedRing& rg = borders.ring;
      const float off = rg.offset_width > 0.0f ? rg.offset_width : 0.0f;
      if (off > 0.0f && (rg.offset_color >> 24u) != 0u) push_ring(rg.inset, off, rg.offset_color);
      push_ring(rg.inset, off + rg.width, rg.color);
    }
    if (css_shadows) {
      for (const host::BoxShadow& s : shadows) {
        if (!first) d += ", ";
        first = false;
        if (s.inset) d += "inset ";
        append_css_float(d, s.offset_x); d += "px "; append_css_float(d, s.offset_y); d += "px ";
        append_css_float(d, s.blur_radius); d += "px "; append_css_float(d, s.spread_radius); d += "px ";
        append_css_rgba(d, s.color);
      }
    }
    d += ";\n";
  }
  if (kind == WidgetKind::Label || kind == WidgetKind::NativeComponent) {
    const host::TextStyle& t = node.text_style;
    d += "  color: "; append_css_rgba(d, t.color);
    d += ";\n  font-size: "; append_css_float(d, t.font_size); d += "px;\n  font-weight: ";
    char wbuf[16];
    if (const int wn = std::snprintf(wbuf, sizeof(wbuf), "%u", std::clamp<unsigned>(t.font_weight, 1u, 1000u)); wn > 0) d.append(wbuf, static_cast<size_t>(wn));
    d += t.font_style == NV_FONT_STYLE_ITALIC ? ";\n  font-style: italic;\n"
       : t.font_style == NV_FONT_STYLE_OBLIQUE ? ";\n  font-style: oblique;\n" : ";\n  font-style: normal;\n";
    if (const std::string fam = font_family_css(t.font_family); !fam.empty()) { d += "  font-family: "; d += fam; d += ";\n"; }
    d += "  font-variation-settings: "; d += host::format_font_settings_css(font_variations);
    d += ";\n  font-feature-settings: "; d += host::format_font_settings_css(font_features); d += ";\n";
    if (t.letter_spacing != 0.0f && std::isfinite(t.letter_spacing)) { d += "  letter-spacing: "; append_css_float(d, t.letter_spacing); d += "px;\n"; }
    if (const double lh = host::line_height_points(t.line_height.unit, t.line_height.value, t.font_size); lh > 0.0) { d += "  line-height: "; append_css_float(d, lh); d += "px;\n"; }
    // `NvGtkHost::Adapter::update` gives custom/dotted/dashed lines to runs or `ClipFade.cpp`.
    const bool css_lines = t.text_decoration_style != NV_TEXT_DECORATION_STYLE_DOTTED &&
                           t.text_decoration_style != NV_TEXT_DECORATION_STYLE_DASHED &&
                           !(node.paragraph.has_value() && host::paragraph_needs_runs(*node.paragraph, t));
    d += "  text-decoration-line:";
    const size_t before_deco = d.size();
    if (css_lines) {
      if ((t.text_decoration & NV_TEXT_DECORATION_UNDERLINE) != 0u) d += " underline";
      if ((t.text_decoration & NV_TEXT_DECORATION_OVERLINE) != 0u) d += " overline";
      if ((t.text_decoration & NV_TEXT_DECORATION_LINE_THROUGH) != 0u) d += " line-through";
    }
    if (d.size() == before_deco) d += " none";
    d += ";\n";
    if (t.text_decoration != 0u && css_lines) {
      d += t.text_decoration_style == NV_TEXT_DECORATION_STYLE_DOUBLE ? "  text-decoration-style: double;\n"
         : t.text_decoration_style == NV_TEXT_DECORATION_STYLE_WAVY ? "  text-decoration-style: wavy;\n"
                                                                    : "  text-decoration-style: solid;\n";
    }
  }
  d += "  min-width: 0px;\n  min-height: 0px;\n}\n";
}

void load_css(GtkCssProvider* provider, const std::string& css) {
#if GTK_CHECK_VERSION(4, 12, 0)
  gtk_css_provider_load_from_string(provider, css.c_str());
#else
  gtk_css_provider_load_from_data(provider, css.data(), static_cast<gssize>(css.size()));
#endif
}

void detach_from_parent(GtkWidget* widget) {
  GtkWidget* parent = widget != nullptr ? gtk_widget_get_parent(widget) : nullptr;
  if (parent == nullptr) return;
  if (GTK_IS_FIXED(parent)) {
    gtk_fixed_remove(GTK_FIXED(parent), widget);
  } else {
    gtk_widget_unparent(widget);
  }
}

void unparent_children(GtkWidget* container) {
  if (container == nullptr) return;
  if (GTK_IS_FIXED(container)) {
    while (GtkWidget* child = gtk_widget_get_first_child(container)) {
      gtk_fixed_remove(GTK_FIXED(container), child);
    }
  } else if (is_paint_fixed(container)) {
    while (GtkWidget* child = gtk_widget_get_first_child(container)) {
      gtk_widget_unparent(child);
    }
  }
}

int px(float v) noexcept {
  // GTK sizes are `int`: clamp before rounding (`lround` of a huge finite float is UB-adjacent).
  constexpr float kMax = 1.0e7f;
  return std::isfinite(v) && v > 0.0f ? static_cast<int>(std::lround(std::min(v, kMax))) : 0;
}

}  // namespace gtk_internal

// --- NvGtkHost: CSS -----------------------------------------------------------------------

bool NvGtkHost::update_box_borders(GtkNodeView& v, const host::NodeData& node) {
  if (!resource_unchanged(v, node.visual.box_borders, v.applied_box_borders_res)) {
    v.applied_box_borders_res = node.visual.box_borders;
    v.box_borders = node.visual.box_borders != 0u
                        ? host::decode_box_borders(scene_resource(node.visual.box_borders, host::kBoxBordersKind))
                        : std::nullopt;
  }
  const bool is_rtl = scene_ != nullptr && host::effective_is_rtl(scene_->reader(), tables_.layout, node.index);
  const host::ResolvedBoxBorders next = host::resolve_box_borders(
      node.visual.border_width, node.visual.border_color, node.visual.border_style,
      v.box_borders ? &*v.box_borders : nullptr, is_rtl,
      node.visual.border_corner_join == NV_BORDER_CORNER_JOIN_FOLLOW_CURVE);
  const auto next_css_side = [&](size_t i) noexcept {
    return (next.has_visible_border() && next.side_present(i)) ? next.sides[i].width : 0.0f;
  };
  const bool inset_changed =
      v.css_border_side(0u) != next_css_side(0u) || v.css_border_side(3u) != next_css_side(3u);
  const bool changed = v.resolved_borders != next;
  v.resolved_borders = next;
  if (inset_changed && v.widget != nullptr) gtk_widget_queue_allocate(v.widget);
  return changed;
}

void NvGtkHost::apply_css(GtkNodeView& view, const host::NodeData& node) {
  bool shadows_changed = false;
  if (!resource_unchanged(view, node.visual.box_shadows, view.applied_box_shadows_res)) {
    view.applied_box_shadows_res = node.visual.box_shadows;
    shadows_changed = host::assign_box_shadows(
        view.box_shadows, node.visual.box_shadows != 0u ? scene_resource(node.visual.box_shadows, host::kBoxShadowsKind)
                                                        : std::span<const uint8_t>{});
  }
  const bool needs_font_settings = view.kind == WidgetKind::Label || view.kind == WidgetKind::NativeComponent;
  if (needs_font_settings) {
    const auto update_font = [&](uint32_t res_id, uint32_t& applied_id, host::Key64 kind, bool features,
                                 std::vector<host::FontSetting>& dst) {
      if (resource_unchanged(view, res_id, applied_id)) return;
      applied_id = res_id;
      if (res_id == 0u) dst.clear();
      else if (auto dec = host::decode_font_settings(scene_resource(res_id, kind), features)) dst = std::move(*dec);
      else dst.clear();
    };
    update_font(node.text_style.font_variations, view.applied_font_variations_res, host::kFontVariationsKind, false,
                view.font_variations);
    update_font(node.text_style.font_features, view.applied_font_features_res, host::kFontFeaturesKind, true,
                view.font_features);
  }
  // CSS `box-shadow` follows the rect: shaped and continuous-squircle boxes paint their shadows
  // along the path instead (`snapshot_masked_child`).
  const bool shaped = host::box_shape_active(view.border_shape_bytes);
#if NV_GTK_CHECK_VERSION(4, 14, 0)
  const bool gsk_squircle = !shaped && view.corner_curve == NV_CORNER_CURVE_CONTINUOUS &&
                            std::isfinite(view.border_radius) && view.border_radius > 0.0f;
#else
  const bool gsk_squircle = false;
#endif
  const bool custom_shadows = shaped || gsk_squircle;
  if (custom_shadows && shadows_changed && view.widget != nullptr) {
    if (GtkWidget* parent = gtk_widget_get_parent(view.widget)) gtk_widget_queue_draw(parent);
    if (view.content != nullptr && view.content == view.widget && gtk_widget_has_css_class(view.content, "nv-blend-host") != FALSE) gtk_widget_queue_draw(view.content);
  }
  char selector_buf[48];
  const int selector_len = std::snprintf(selector_buf, sizeof(selector_buf), "nv-host-%u-node-%u",
                                         host_instance_id_, view.id);
  const std::string_view selector(selector_buf, selector_len > 0 ? static_cast<size_t>(selector_len) : 0u);
  const bool defer_label_bg = view.kind == WidgetKind::Label &&
                              std::any_of(view.text_lines.begin(), view.text_lines.end(), [](const GtkTextLines& t) {
                                return (t.lines.lines & host::kLinesBehindText) != 0u && (t.lines.rgba >> 24u) != 0u;
                              });
  gtk_internal::build_css_rule_into(css_scratch_, selector, node, view.kind,
                                    custom_shadows ? std::span<const host::BoxShadow>{}
                                                   : std::span<const host::BoxShadow>(view.box_shadows),
                                    view.resolved_borders,
                                    view.background_fill,
                                    needs_font_settings ? std::span<const host::FontSetting>(view.font_variations)
                                                        : std::span<const host::FontSetting>{},
                                    needs_font_settings ? std::span<const host::FontSetting>(view.font_features)
                                                        : std::span<const host::FontSetting>{},
                                    shaped,
                                    view.kind == WidgetKind::NativeComponent &&
                                        view.widget != nullptr && GTK_IS_EDITABLE(view.widget),
                                    defer_label_bg);
  set_css_rule(view.id, css_scratch_);
}

std::string NvGtkHost::scoped_class(uint32_t node_id) const {
  char buf[48];
  const int n = std::snprintf(buf, sizeof(buf), "nv-host-%u-node-%u", host_instance_id_, node_id);
  return std::string(buf, n > 0 ? static_cast<size_t>(n) : 0u);
}

void NvGtkHost::set_css_rule(uint32_t node_id, std::string_view rule) {
  auto [it, inserted] = css_rules_.try_emplace(node_id);
  if (!inserted && it->second == rule) return;
  it->second.assign(rule);
  css_dirty_ = true;
}

void NvGtkHost::flush_css() {
  if (!css_dirty_) return;
  std::vector<uint32_t> ids;
  ids.reserve(css_rules_.size());
  for (const auto& [id, _] : css_rules_) ids.push_back(id);
  std::sort(ids.begin(), ids.end());
  active_css_.clear();
  for (const uint32_t id : ids) active_css_ += css_rules_[id];
  active_css_ += ".nv-blend-host { background-color: transparent; background-image: none; }\n";
  gtk_internal::load_css(css_provider_, active_css_);
  css_dirty_ = false;
}

}  // namespace nv::gtk
