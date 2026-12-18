#include <nv/gtk/internal.hpp>

#include <nv/host/box_shape.hpp>
#include <nv/host/font_family.hpp>

#include <algorithm>
#include <cmath>
#include <string>

namespace nv::gtk {

namespace gtk_internal {

std::string css_float(double value) {
  if (!std::isfinite(value)) return "0";
  char buf[G_ASCII_DTOSTR_BUF_SIZE];
  g_ascii_formatd(buf, sizeof(buf), "%.4f", value);
  std::string out(buf);
  if (out.find('.') != std::string::npos) {
    while (!out.empty() && out.back() == '0') out.pop_back();
    if (!out.empty() && out.back() == '.') out.pop_back();
  }
  return (out.empty() || out == "-0") ? std::string("0") : out;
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
  const auto ch = [rgba](uint32_t shift) { return std::to_string((rgba >> shift) & 0xFFu); };
  return "rgba(" + ch(0u) + ", " + ch(8u) + ", " + ch(16u) + ", " +
         css_float(static_cast<double>((rgba >> 24u) & 0xFFu) / 255.0) + ")";
}

std::string css_background_fill(const std::optional<host::BackgroundFill>& fill, uint32_t fallback_rgba) {
  if (fill) {
    if (fill->kind == host::BackgroundFill::Kind::WideSolid) {
      if (!fill->wide_solid.is_visible()) return "transparent";
#if GTK_CHECK_VERSION(4, 16, 0)
      const host::WideColor css_col =
          fill->wide_solid.space == host::ColorSpace::LinearDisplayP3
              ? host::wide_color_to_space(fill->wide_solid, host::ColorSpace::DisplayP3)
              : fill->wide_solid;
      return host::wide_color_to_css_color4(css_col);
#else
      return css_rgba(host::wide_color_to_srgb_gamut_mapped_rgba(fill->wide_solid));
#endif
    }
    if (fill->kind == host::BackgroundFill::Kind::Solid) {
      return fill->solid_rgba != 0u ? css_rgba(fill->solid_rgba) : std::string("transparent");
    }
  }
  return fallback_rgba != 0u ? css_rgba(fallback_rgba) : std::string("transparent");
}

const char* cursor_name(uint8_t cursor) noexcept {
  switch (cursor) {
    case NV_CURSOR_KIND_DEFAULT: return "default";
    case NV_CURSOR_KIND_POINTER: return "pointer";
    case NV_CURSOR_KIND_TEXT: return "text";
    case NV_CURSOR_KIND_GRAB: return "grab";
    case NV_CURSOR_KIND_GRABBING: return "grabbing";
    case NV_CURSOR_KIND_NOT_ALLOWED: return "not-allowed";
    case NV_CURSOR_KIND_COL_RESIZE: return "col-resize";
    case NV_CURSOR_KIND_ROW_RESIZE: return "row-resize";
    case NV_CURSOR_KIND_MOVE: return "move";
    case NV_CURSOR_KIND_CROSSHAIR: return "crosshair";
    case NV_CURSOR_KIND_PROGRESS: return "progress";
    case NV_CURSOR_KIND_WAIT: return "wait";
    case NV_CURSOR_KIND_COPY: return "copy";
    case NV_CURSOR_KIND_ALIAS: return "alias";
    default: return nullptr;  // auto: inherit
  }
}

std::string build_css_rule(const std::string& selector, const host::NodeData& node, WidgetKind kind,
                           std::span<const host::BoxShadow> shadows,
                           const std::optional<host::BackgroundFill>& bg_fill,
                           std::span<const host::FontSetting> font_variations,
                           std::span<const host::FontSetting> font_features, bool has_border_shape,
                           bool text_inset) {
  const host::VisualStyle& v = node.visual;
  std::string d;
  d.reserve(256u);
  d += "  background-color: " +
       (has_border_shape ? std::string("transparent") : css_background_fill(bg_fill, v.background)) + ";\n";
  d += "  background-image: none;\n";
#if GTK_CHECK_VERSION(4, 14, 0)
  const bool gsk_squircle =
      !has_border_shape && v.corner_curve == NV_CORNER_CURVE_CONTINUOUS && std::isfinite(v.border_radius) &&
      v.border_radius > 0.0f;
#else
  const bool gsk_squircle = false;
#endif
  if (!has_border_shape && !gsk_squircle && std::isfinite(v.border_radius) && v.border_radius > 0.0f) {
    d += "  border-radius: " + css_float(v.border_radius) + "px;\n";
  }
  const bool css_border = std::isfinite(v.border_width) && v.border_width > 0.0f && v.border_color != 0u;
  if (text_inset) {
    const float bw = css_border ? v.border_width : 0.0f;
    const auto inset = [&](float v_) { return css_float(std::max(0.0f, std::isfinite(v_) ? v_ - bw : 0.0f)) + "px"; };
    const NvLayoutRect& c = node.content;
    d += "  padding: " + inset(c.y) + " " + inset(node.rect.width - c.x - c.width) + " " +
         inset(node.rect.height - c.y - c.height) + " " + inset(c.x) + ";\n";
  }
  if (css_border) {
    d += "  border: " + css_float(v.border_width) + "px solid " +
         ((has_border_shape || gsk_squircle) ? std::string("transparent") : css_rgba(v.border_color)) + ";\n";
  } else if (kind != WidgetKind::NativeComponent) {
    d += "  border: 0px none transparent;\n";
  }
  if (!has_border_shape && std::isfinite(v.outline_width) && v.outline_width > 0.0f && (v.outline_color >> 24u) != 0u) {
    d += "  outline: " + css_float(v.outline_width) + "px solid " + css_rgba(v.outline_color) + ";\n";
    const float off = std::isfinite(v.outline_offset) ? v.outline_offset : 0.0f;
    d += "  outline-offset: " + css_float(off) + "px;\n";
  } else if (kind != WidgetKind::NativeComponent) {
    d += "  outline: 0px none transparent;\n";
    d += "  outline-offset: 0px;\n";
  }
  if (!shadows.empty()) {
    d += "  box-shadow: ";
    for (size_t i = 0; i < shadows.size(); ++i) {
      const host::BoxShadow& s = shadows[i];
      if (i != 0u) d += ", ";
      if (s.inset) d += "inset ";
      d += css_float(s.offset_x) + "px " + css_float(s.offset_y) + "px " + css_float(s.blur_radius) + "px " +
           css_float(s.spread_radius) + "px " + css_rgba(s.color);
    }
    d += ";\n";
  }
  // Inherited typography applies to text-bearing and native-component widgets.
  if (kind == WidgetKind::Label || kind == WidgetKind::NativeComponent) {
    const host::TextStyle& t = node.text_style;
    d += "  color: " + css_rgba(t.color) + ";\n";
    d += "  font-size: " + css_float(t.font_size) + "px;\n";
    d += "  font-weight: " + std::to_string(std::clamp<unsigned>(t.font_weight, 1u, 1000u)) + ";\n";
    d += t.font_style == NV_FONT_STYLE_ITALIC    ? "  font-style: italic;\n"
         : t.font_style == NV_FONT_STYLE_OBLIQUE ? "  font-style: oblique;\n"
                                                  : "  font-style: normal;\n";
    if (const std::string family = font_family_css(t.font_family); !family.empty()) {
      d += "  font-family: " + family + ";\n";
    }
    d += "  font-variation-settings: " + host::format_font_settings_css(font_variations) + ";\n";
    d += "  font-feature-settings: " + host::format_font_settings_css(font_features) + ";\n";
    if (t.letter_spacing != 0.0f && std::isfinite(t.letter_spacing)) {
      d += "  letter-spacing: " + css_float(t.letter_spacing) + "px;\n";
    }
    // Absolute: GTK scales a unit-less `line-height` by the font's natural line height.
    if (const double lh = host::line_height_points(t.line_height.unit, t.line_height.value, t.font_size); lh > 0.0) {
      d += "  line-height: " + css_float(lh) + "px;\n";
    }
    std::string deco;
    if ((t.text_decoration & NV_TEXT_DECORATION_UNDERLINE) != 0u) deco += " underline";
    if ((t.text_decoration & NV_TEXT_DECORATION_OVERLINE) != 0u) deco += " overline";
    if ((t.text_decoration & NV_TEXT_DECORATION_LINE_THROUGH) != 0u) deco += " line-through";
    d += "  text-decoration-line:" + (deco.empty() ? std::string(" none") : deco) + ";\n";
  }
  d += "  min-width: 0px;\n  min-height: 0px;\n";
  return "." + selector + " {\n" + d + "}\n";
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

void NvGtkHost::apply_css(GtkNodeView& view, const host::NodeData& node) {
  std::vector<host::BoxShadow> shadows;
  if (auto decoded = host::decode_box_shadows(scene_resource(node.visual.box_shadows, host::kBoxShadowsKind))) {
    shadows = std::move(*decoded);
  }
  std::optional<host::BackgroundFill> bg_fill;
  if (node.visual.background_fill != 0u) {
    bg_fill = host::decode_background_fill(scene_resource(node.visual.background_fill, host::kBackgroundFillKind));
  }
  const auto settings = [&](uint32_t id, host::Key64 kind, bool features) {
    return host::decode_font_settings(scene_resource(id, kind), features).value_or(std::vector<host::FontSetting>{});
  };
  const std::vector<host::FontSetting> variations =
      settings(node.text_style.font_variations, host::kFontVariationsKind, false);
  const std::vector<host::FontSetting> features = settings(node.text_style.font_features, host::kFontFeaturesKind, true);
  // CSS `box-shadow` follows the rect: shaped boxes paint their shadows along the shape instead
  // (`snapshot_masked_child`).
  const bool shaped = host::box_shape_active(view.border_shape_bytes);
  std::vector<host::BoxShadow> next_shape_shadows = shaped ? shadows : std::vector<host::BoxShadow>{};
  if (view.shape_shadows != next_shape_shadows) {
    view.shape_shadows = std::move(next_shape_shadows);
    // The parent's snapshot paints them (`snapshot_masked_child`).
    if (view.widget != nullptr) {
      if (GtkWidget* parent = gtk_widget_get_parent(view.widget)) gtk_widget_queue_draw(parent);
    }
  }
  set_css_rule(view.id, gtk_internal::build_css_rule(scoped_class(view.id), node, view.kind,
                                                     shaped ? std::span<const host::BoxShadow>{} : shadows, bg_fill,
                                                     variations, features, shaped,
                                                     view.kind == WidgetKind::NativeComponent &&
                                                         view.widget != nullptr && GTK_IS_EDITABLE(view.widget)));
}

std::string NvGtkHost::scoped_class(uint32_t node_id) const {
  return "nv-host-" + std::to_string(host_instance_id_) + "-node-" + std::to_string(node_id);
}

void NvGtkHost::set_css_rule(uint32_t node_id, std::string rule) {
  auto [it, inserted] = css_rules_.try_emplace(node_id);
  if (!inserted && it->second == rule) return;
  it->second = std::move(rule);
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
  gtk_internal::load_css(css_provider_, active_css_);
  css_dirty_ = false;
}

}  // namespace nv::gtk
