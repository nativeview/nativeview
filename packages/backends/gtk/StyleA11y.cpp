#include <nv/gtk/internal.hpp>

#include <nv/host/box_shape.hpp>
#include <nv/host/font_family.hpp>

#include <algorithm>
#include <cmath>
#include <string>

namespace nv::gtk {

bool operator==(const GtkNodeSemantics& a, const GtkNodeSemantics& b) noexcept {
  const auto same_f = [](float x, float y) { return (std::isnan(x) && std::isnan(y)) || x == y; };
  return a.role == b.role && a.label == b.label && a.hint == b.hint && a.value_text == b.value_text &&
         a.placeholder == b.placeholder && a.level == b.level && a.checked == b.checked &&
         a.selected == b.selected && a.current == b.current && a.expanded == b.expanded && a.pressed == b.pressed &&
         same_f(a.value_now, b.value_now) && same_f(a.value_min, b.value_min) && same_f(a.value_max, b.value_max) &&
         a.disabled == b.disabled && a.hidden == b.hidden && a.secure == b.secure && a.multiline == b.multiline &&
         a.read_only == b.read_only && a.required == b.required && a.modal == b.modal && a.live == b.live && a.invalid == b.invalid &&
         a.busy == b.busy && a.multiselectable == b.multiselectable && a.orientation == b.orientation &&
         a.autocomplete == b.autocomplete && a.controls == b.controls && a.labelled_by == b.labelled_by &&
         a.described_by == b.described_by && a.active_descendant == b.active_descendant;
}

GtkAccessibleRole aria_role_to_gtk(uint8_t role) noexcept {
  switch (role) {
    case NV_ARIA_ROLE_BUTTON: return GTK_ACCESSIBLE_ROLE_BUTTON;
    case NV_ARIA_ROLE_LINK: return GTK_ACCESSIBLE_ROLE_LINK;
    case NV_ARIA_ROLE_HEADING: return GTK_ACCESSIBLE_ROLE_HEADING;
    case NV_ARIA_ROLE_TEXT: return GTK_ACCESSIBLE_ROLE_LABEL;
    case NV_ARIA_ROLE_IMAGE: return GTK_ACCESSIBLE_ROLE_IMG;
    case NV_ARIA_ROLE_TEXT_BOX: return GTK_ACCESSIBLE_ROLE_TEXT_BOX;
    case NV_ARIA_ROLE_SEARCH_BOX: return GTK_ACCESSIBLE_ROLE_SEARCH_BOX;
    case NV_ARIA_ROLE_CHECKBOX: return GTK_ACCESSIBLE_ROLE_CHECKBOX;
    case NV_ARIA_ROLE_SWITCH: return GTK_ACCESSIBLE_ROLE_SWITCH;
    case NV_ARIA_ROLE_RADIO: return GTK_ACCESSIBLE_ROLE_RADIO;
    case NV_ARIA_ROLE_SLIDER: return GTK_ACCESSIBLE_ROLE_SLIDER;
    case NV_ARIA_ROLE_TAB: return GTK_ACCESSIBLE_ROLE_TAB;
    case NV_ARIA_ROLE_TAB_LIST: return GTK_ACCESSIBLE_ROLE_TAB_LIST;
    case NV_ARIA_ROLE_TAB_PANEL: return GTK_ACCESSIBLE_ROLE_TAB_PANEL;
    case NV_ARIA_ROLE_DIALOG: return GTK_ACCESSIBLE_ROLE_DIALOG;
    case NV_ARIA_ROLE_ALERT_DIALOG: return GTK_ACCESSIBLE_ROLE_ALERT_DIALOG;
    case NV_ARIA_ROLE_ALERT: return GTK_ACCESSIBLE_ROLE_ALERT;
    case NV_ARIA_ROLE_STATUS: return GTK_ACCESSIBLE_ROLE_STATUS;
    case NV_ARIA_ROLE_TOOLTIP: return GTK_ACCESSIBLE_ROLE_TOOLTIP;
    case NV_ARIA_ROLE_NAVIGATION: return GTK_ACCESSIBLE_ROLE_NAVIGATION;
    case NV_ARIA_ROLE_MAIN: return GTK_ACCESSIBLE_ROLE_MAIN;
#if GTK_CHECK_VERSION(4, 14, 0)
    case NV_ARIA_ROLE_ARTICLE: return GTK_ACCESSIBLE_ROLE_ARTICLE;
#endif
    // GTK has no complementary / contentinfo roles, and `LANDMARK` is abstract (GTK rejects it
    // with a critical). `REGION` is the concrete ARIA landmark GTK offers.
    case NV_ARIA_ROLE_COMPLEMENTARY:
    case NV_ARIA_ROLE_CONTENT_INFO: return GTK_ACCESSIBLE_ROLE_REGION;
    case NV_ARIA_ROLE_BANNER: return GTK_ACCESSIBLE_ROLE_BANNER;
    case NV_ARIA_ROLE_FORM: return GTK_ACCESSIBLE_ROLE_FORM;
    case NV_ARIA_ROLE_REGION: return GTK_ACCESSIBLE_ROLE_REGION;
    case NV_ARIA_ROLE_GROUP: return GTK_ACCESSIBLE_ROLE_GROUP;
    case NV_ARIA_ROLE_LIST: return GTK_ACCESSIBLE_ROLE_LIST;
    case NV_ARIA_ROLE_LIST_ITEM: return GTK_ACCESSIBLE_ROLE_LIST_ITEM;
    case NV_ARIA_ROLE_LIST_BOX: return GTK_ACCESSIBLE_ROLE_LIST_BOX;
    case NV_ARIA_ROLE_OPTION: return GTK_ACCESSIBLE_ROLE_OPTION;
    case NV_ARIA_ROLE_MENU: return GTK_ACCESSIBLE_ROLE_MENU;
    case NV_ARIA_ROLE_MENU_ITEM: return GTK_ACCESSIBLE_ROLE_MENU_ITEM;
    case NV_ARIA_ROLE_SEPARATOR: return GTK_ACCESSIBLE_ROLE_SEPARATOR;
    case NV_ARIA_ROLE_PRESENTATION: return GTK_ACCESSIBLE_ROLE_PRESENTATION;
    case NV_ARIA_ROLE_TABLE: return GTK_ACCESSIBLE_ROLE_TABLE;
    case NV_ARIA_ROLE_ROW: return GTK_ACCESSIBLE_ROLE_ROW;
    case NV_ARIA_ROLE_CELL: return GTK_ACCESSIBLE_ROLE_CELL;
    case NV_ARIA_ROLE_COLUMN_HEADER: return GTK_ACCESSIBLE_ROLE_COLUMN_HEADER;
    case NV_ARIA_ROLE_ROW_HEADER: return GTK_ACCESSIBLE_ROLE_ROW_HEADER;
    case NV_ARIA_ROLE_PROGRESS_BAR: return GTK_ACCESSIBLE_ROLE_PROGRESS_BAR;
    case NV_ARIA_ROLE_METER: return GTK_ACCESSIBLE_ROLE_METER;
    case NV_ARIA_ROLE_COMBO_BOX: return GTK_ACCESSIBLE_ROLE_COMBO_BOX;
    case NV_ARIA_ROLE_GRID: return GTK_ACCESSIBLE_ROLE_GRID;
    case NV_ARIA_ROLE_GRID_CELL: return GTK_ACCESSIBLE_ROLE_GRID_CELL;
    case NV_ARIA_ROLE_TREE: return GTK_ACCESSIBLE_ROLE_TREE;
    case NV_ARIA_ROLE_TREE_ITEM: return GTK_ACCESSIBLE_ROLE_TREE_ITEM;
    default: return GTK_ACCESSIBLE_ROLE_GENERIC;  // scroll area, code, code block: no GTK role
  }
}

/// Explicit `nv.accessibility.role`, else the node kind's native role (`host::aria_role`).
GtkAccessibleRole gtk_internal::accessible_role(const host::NodeData& node) noexcept {
  const std::optional<uint8_t> role = host::aria_role(node);
  return role ? aria_role_to_gtk(*role) : GTK_ACCESSIBLE_ROLE_GENERIC;
}

namespace {

GtkAccessibleTristate tristate(uint8_t v) noexcept {
  if (v == NV_ARIA_TRI_STATE_TRUE) return GTK_ACCESSIBLE_TRISTATE_TRUE;
  if (v == NV_ARIA_TRI_STATE_MIXED) return GTK_ACCESSIBLE_TRISTATE_MIXED;
  return GTK_ACCESSIBLE_TRISTATE_FALSE;
}

void set_or_reset_string(GtkAccessible* acc, GtkAccessibleProperty prop, const std::string& v) {
  if (!v.empty()) gtk_accessible_update_property(acc, prop, v.c_str(), -1);
  else gtk_accessible_reset_property(acc, prop);
}

void set_or_reset_double(GtkAccessible* acc, GtkAccessibleProperty prop, float v) {
  if (std::isfinite(v)) gtk_accessible_update_property(acc, prop, static_cast<double>(v), -1);
  else gtk_accessible_reset_property(acc, prop);
}

}  // namespace

namespace gtk_internal {

WidgetKind widget_kind(const host::NodeData& node, bool realizing_paint) noexcept {
  if (realizing_paint) return WidgetKind::Fixed;
  switch (node.kind) {
    case host::NodeKind::Text: return WidgetKind::Label;
    case host::NodeKind::Scroll: return WidgetKind::Scrolled;
    case host::NodeKind::View:
      if (node.paragraph.has_value()) return WidgetKind::Label;
      break;
    default: break;
  }
  return node.scrollable() ? WidgetKind::Scrolled : WidgetKind::Fixed;
}

GtkNodeSemantics node_semantics(const host::NodeData& node, std::optional<host::AriaRelations> relations) {
  GtkNodeSemantics s;
  s.role = accessible_role(node);
  const host::AccessibilityData& a = node.a11y;
  s.disabled = node.interaction.disabled;
  s.hidden = a.hidden || node.display_none || node.visibility_hidden;
  if (s.hidden) { if (!node.debug_id.id.empty()) s.label.assign(host::raw_accessible_label(node)); return s; }
  if (host::is_effective_presentation(node)) return s;
  s.label.assign(host::accessible_label(node));
  s.hint.assign(a.hint);
  s.value_text.assign(a.value_text);
  s.level = a.level;
  s.checked = a.checked;
  s.selected = a.selected;
  s.current = a.current;
  s.expanded = a.expanded;
  s.pressed = a.pressed;
  s.value_now = a.value_now;
  s.value_min = a.value_min;
  s.value_max = a.value_max;
  s.modal = a.modal;
  s.live = a.live;
  s.invalid = a.invalid;
  s.busy = a.busy; s.multiline = a.multiline; s.read_only = a.read_only; s.required = a.required;
  s.multiselectable = a.multiselectable;
  s.orientation = a.orientation;
  s.autocomplete = a.autocomplete;
  if (relations) {
    s.controls.assign(relations->controls);
    s.labelled_by.assign(relations->labelled_by);
    s.described_by.assign(relations->described_by);
    s.active_descendant.assign(relations->active_descendant);
  }
  return s;
}

void apply_accessibility(GtkWidget* widget, const GtkNodeSemantics& s) {
  GtkAccessible* acc = GTK_ACCESSIBLE(widget);
  set_or_reset_string(acc, GTK_ACCESSIBLE_PROPERTY_LABEL, s.label);
  set_or_reset_string(acc, GTK_ACCESSIBLE_PROPERTY_DESCRIPTION, s.hint);
  set_or_reset_string(acc, GTK_ACCESSIBLE_PROPERTY_VALUE_TEXT, s.value_text);
  set_or_reset_string(acc, GTK_ACCESSIBLE_PROPERTY_PLACEHOLDER, s.placeholder);
  set_or_reset_double(acc, GTK_ACCESSIBLE_PROPERTY_VALUE_NOW, s.value_now);
  set_or_reset_double(acc, GTK_ACCESSIBLE_PROPERTY_VALUE_MIN, s.value_min);
  set_or_reset_double(acc, GTK_ACCESSIBLE_PROPERTY_VALUE_MAX, s.value_max);
  if (s.level != 0u) {
    gtk_accessible_update_property(acc, GTK_ACCESSIBLE_PROPERTY_LEVEL, static_cast<int>(s.level), -1);
  } else {
    gtk_accessible_reset_property(acc, GTK_ACCESSIBLE_PROPERTY_LEVEL);
  }
  gtk_accessible_update_property(acc, GTK_ACCESSIBLE_PROPERTY_MULTI_LINE, s.multiline ? TRUE : FALSE,
                                 GTK_ACCESSIBLE_PROPERTY_READ_ONLY, s.read_only ? TRUE : FALSE, GTK_ACCESSIBLE_PROPERTY_REQUIRED, s.required ? TRUE : FALSE,
                                 GTK_ACCESSIBLE_PROPERTY_MODAL, s.modal ? TRUE : FALSE,
                                 GTK_ACCESSIBLE_PROPERTY_MULTI_SELECTABLE, s.multiselectable ? TRUE : FALSE, -1);
  if (s.orientation.has_value()) {
    const GtkOrientation orient = *s.orientation == NV_ARIA_ORIENTATION_VERTICAL ? GTK_ORIENTATION_VERTICAL
                                                                                  : GTK_ORIENTATION_HORIZONTAL;
    gtk_accessible_update_property(acc, GTK_ACCESSIBLE_PROPERTY_ORIENTATION, orient, -1);
  } else {
    gtk_accessible_reset_property(acc, GTK_ACCESSIBLE_PROPERTY_ORIENTATION);
  }
  if (s.autocomplete.has_value()) {
    const GtkAccessibleAutocomplete ac =
        *s.autocomplete == NV_ARIA_AUTO_COMPLETE_INLINE ? GTK_ACCESSIBLE_AUTOCOMPLETE_INLINE
        : *s.autocomplete == NV_ARIA_AUTO_COMPLETE_LIST ? GTK_ACCESSIBLE_AUTOCOMPLETE_LIST
                                                         : GTK_ACCESSIBLE_AUTOCOMPLETE_NONE;
    gtk_accessible_update_property(acc, GTK_ACCESSIBLE_PROPERTY_AUTOCOMPLETE, ac, -1);
  } else {
    gtk_accessible_reset_property(acc, GTK_ACCESSIBLE_PROPERTY_AUTOCOMPLETE);
  }
  gtk_accessible_update_state(acc, GTK_ACCESSIBLE_STATE_DISABLED, s.disabled ? TRUE : FALSE,
                              GTK_ACCESSIBLE_STATE_HIDDEN, s.hidden ? TRUE : FALSE,
                              GTK_ACCESSIBLE_STATE_BUSY, s.busy ? TRUE : FALSE,
                              GTK_ACCESSIBLE_STATE_INVALID,
                              s.invalid ? GTK_ACCESSIBLE_INVALID_TRUE : GTK_ACCESSIBLE_INVALID_FALSE, -1);
  if (s.checked.has_value()) {
    gtk_accessible_update_state(acc, GTK_ACCESSIBLE_STATE_CHECKED, tristate(*s.checked), -1);
  } else {
    gtk_accessible_reset_state(acc, GTK_ACCESSIBLE_STATE_CHECKED);
  }
  if (s.pressed.has_value()) {
    gtk_accessible_update_state(acc, GTK_ACCESSIBLE_STATE_PRESSED, tristate(*s.pressed), -1);
  } else {
    gtk_accessible_reset_state(acc, GTK_ACCESSIBLE_STATE_PRESSED);
  }
  if (s.selected.has_value() || s.current.has_value()) {
    const gboolean sel =
        (s.selected.has_value() && *s.selected == NV_ARIA_TRI_STATE_TRUE) || s.current.has_value() ? TRUE : FALSE;
    gtk_accessible_update_state(acc, GTK_ACCESSIBLE_STATE_SELECTED, sel, -1);
  } else {
    gtk_accessible_reset_state(acc, GTK_ACCESSIBLE_STATE_SELECTED);
  }
  if (s.expanded.has_value()) {
    gtk_accessible_update_state(acc, GTK_ACCESSIBLE_STATE_EXPANDED,
                                *s.expanded == NV_ARIA_TRI_STATE_TRUE ? TRUE : FALSE, -1);
  } else {
    gtk_accessible_reset_state(acc, GTK_ACCESSIBLE_STATE_EXPANDED);
  }
  gtk_widget_set_sensitive(widget, s.disabled ? FALSE : TRUE);
}

void set_accessible_relation(GtkAccessible* acc, GtkAccessibleRelation rel, const std::vector<GtkWidget*>& targets) {
  if (targets.empty()) {
    gtk_accessible_reset_relation(acc, rel);
    return;
  }
  GValue value = G_VALUE_INIT;
  gtk_accessible_relation_init_value(rel, &value);
  if (G_VALUE_HOLDS(&value, GTK_TYPE_ACCESSIBLE)) {
    g_value_set_object(&value, GTK_ACCESSIBLE(targets.front()));
    gtk_accessible_update_relation_value(acc, 1, &rel, &value);
  } else {
#if GTK_CHECK_VERSION(4, 14, 0)
    if (G_VALUE_HOLDS(&value, GTK_ACCESSIBLE_LIST)) {
      std::vector<GtkAccessible*> accs;
      accs.reserve(targets.size());
      for (GtkWidget* w : targets) accs.push_back(GTK_ACCESSIBLE(w));
      GtkAccessibleList* list = gtk_accessible_list_new_from_array(accs.data(), accs.size());
      g_value_take_boxed(&value, list);
      gtk_accessible_update_relation_value(acc, 1, &rel, &value);
    } else
#endif
    {
      GList* glist = nullptr;
      for (auto it = targets.rbegin(); it != targets.rend(); ++it) {
        glist = g_list_prepend(glist, GTK_ACCESSIBLE(*it));
      }
      g_value_set_pointer(&value, glist);
      gtk_accessible_update_relation_value(acc, 1, &rel, &value);
      g_list_free(glist);
    }
  }
  g_value_unset(&value);
}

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

// --- NvGtkHost: semantics & CSS -----------------------------------------------------------

std::optional<GtkNodeSemantics> NvGtkHost::accessibility_info_for_node_id(uint32_t node_id) const {
  auto& tree = const_cast<host::RetainedTree<Adapter>&>(tree_);
  GtkNodeView* const* view = tree.find(node_id);
  if (view == nullptr || *view == nullptr) return std::nullopt;
  return (*view)->sem;
}

std::vector<GtkWidget*> NvGtkHost::accessible_relation_targets(uint32_t node_id,
                                                                GtkAccessibleRelation rel) const {
  auto& tree = const_cast<host::RetainedTree<Adapter>&>(tree_);
  GtkNodeView* const* view = tree.find(node_id);
  if (view == nullptr || *view == nullptr) return {};
  const auto it = (*view)->applied_relations.find(static_cast<int>(rel));
  return it != (*view)->applied_relations.end() ? it->second : std::vector<GtkWidget*>{};
}

void NvGtkHost::announce_live_region(GtkWidget* widget, const GtkNodeSemantics& before,
                                      const GtkNodeSemantics& after, bool initial) {
  if (!after.live.has_value() || *after.live == NV_ARIA_LIVE_OFF || after.hidden) return;
  const std::string& msg = !after.label.empty() ? after.label : after.value_text;
  if (msg.empty()) return;
  const std::string& prev_msg = !before.label.empty() ? before.label : before.value_text;
  if (!initial && msg == prev_msg && before.live == after.live) return;
  ++live_announcement_count_;
  last_live_announcement_ = msg;
#if GTK_CHECK_VERSION(4, 14, 0)
  const GtkAccessibleAnnouncementPriority prio = *after.live == NV_ARIA_LIVE_ASSERTIVE
                                                     ? GTK_ACCESSIBLE_ANNOUNCEMENT_PRIORITY_HIGH
                                                     : GTK_ACCESSIBLE_ANNOUNCEMENT_PRIORITY_MEDIUM;
  gtk_accessible_announce(GTK_ACCESSIBLE(widget), msg.c_str(), prio);
#else
  (void)widget;
#endif
}

void NvGtkHost::apply_semantics(GtkNodeView& view, const host::NodeData& node) {
  std::optional<host::AriaRelations> rels;
  if (node.a11y.relations != 0u) {
    rels = host::decode_aria_relations(scene_resource(node.a11y.relations, host::kAriaRelationsKind));
  }
  if (view.aria_relations_res != node.a11y.relations) {
    view.aria_relations_res = node.a11y.relations;
    relations_dirty_ = true;
  }
  GtkNodeSemantics sem = gtk_internal::node_semantics(node, rels);
  if (sem == view.sem && view.synced) return;
  const bool rels_changed = !view.synced || sem.controls != view.sem.controls ||
                            sem.labelled_by != view.sem.labelled_by || sem.described_by != view.sem.described_by ||
                            sem.active_descendant != view.sem.active_descendant;
  if (rels_changed) relations_dirty_ = true;
  const GtkNodeSemantics prev = std::move(view.sem);
  view.sem = std::move(sem);
  gtk_internal::apply_accessibility(view.widget, view.sem);
  if (view.inert) gtk_accessible_update_state(GTK_ACCESSIBLE(view.widget), GTK_ACCESSIBLE_STATE_HIDDEN, TRUE, -1);
  announce_live_region(view.widget, prev, view.sem, !view.synced);
}

void NvGtkHost::update_native_semantics(uint32_t node_id, const std::function<void(GtkNodeSemantics&)>& fn) {
  GtkNodeView* const* found = tree_.find(node_id);
  if (found == nullptr || *found == nullptr) return;
  GtkNodeView& view = **found;
  const GtkNodeSemantics prev = view.sem;
  fn(view.sem);
  if (view.sem == prev) return;
  gtk_internal::apply_accessibility(view.widget, view.sem);
  if (view.inert) gtk_accessible_update_state(GTK_ACCESSIBLE(view.widget), GTK_ACCESSIBLE_STATE_HIDDEN, TRUE, -1);
}

void NvGtkHost::sync_aria_relations() {
  if (!relations_dirty_) return;
  relations_dirty_ = false;
  std::unordered_map<std::string_view, GtkWidget*> by_id;
  tree_.for_each_view([&](GtkNodeView* v) {
    if (v != nullptr && !v->dom_id.empty()) by_id.emplace(v->dom_id, v->widget);
  });
  const auto resolve_and_apply = [&](GtkNodeView* v, GtkAccessibleRelation rel, std::string_view idrefs, bool single) {
    std::vector<GtkWidget*> targets;
    for (const std::string_view token : host::split_ascii_ws(idrefs)) {
      if (const auto it = by_id.find(token); it != by_id.end()) {
        targets.push_back(it->second);
        if (single) break;
      }
    }
    const int key = static_cast<int>(rel);
    auto& prev = v->applied_relations[key];
    if (prev == targets) return;
    prev = std::move(targets);
    gtk_internal::set_accessible_relation(GTK_ACCESSIBLE(v->widget), rel, prev);
  };
  tree_.for_each_view([&](GtkNodeView* v) {
    if (v == nullptr) return;
    resolve_and_apply(v, GTK_ACCESSIBLE_RELATION_LABELLED_BY, v->sem.labelled_by, false);
    resolve_and_apply(v, GTK_ACCESSIBLE_RELATION_DESCRIBED_BY, v->sem.described_by, false);
    resolve_and_apply(v, GTK_ACCESSIBLE_RELATION_CONTROLS, v->sem.controls, false);
    resolve_and_apply(v, GTK_ACCESSIBLE_RELATION_ACTIVE_DESCENDANT, v->sem.active_descendant, true);
  });
}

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
