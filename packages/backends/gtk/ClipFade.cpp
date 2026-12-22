// GTK4 snapshot masking (`clip-path` with EvenOdd polygons, G2 continuous squircles with stroked
// borders) and scroll `fading_edge_length` masking, split out of `Reconciler.cpp`.
#include <nv/gtk/internal.hpp>

#include <nv/host/box_shape.hpp>

#include <algorithm>
#include <cmath>

namespace nv::gtk {

namespace {

// Single-child bin inside `GtkScrolledWindow` applying `gtk_snapshot_push_mask` linear gradients
// for `Scroll::fading_edge_length` (1-branch no-op when `fading_edge_length == 0`).
struct NvGtkFadeBin {
  GtkWidget parent_instance;
  GtkNodeView* view;
};
struct NvGtkFadeBinClass {
  GtkWidgetClass parent_class;
};
G_DEFINE_TYPE(NvGtkFadeBin, nv_gtk_fade_bin, GTK_TYPE_WIDGET)

void nv_gtk_fade_bin_dispose(GObject* object) {
  auto* self = reinterpret_cast<NvGtkFadeBin*>(object);
  self->view = nullptr;
  while (GtkWidget* child = gtk_widget_get_first_child(GTK_WIDGET(object))) gtk_widget_unparent(child);
  G_OBJECT_CLASS(nv_gtk_fade_bin_parent_class)->dispose(object);
}

void nv_gtk_fade_bin_snapshot(GtkWidget* widget, GtkSnapshot* snapshot) {
  auto* self = reinterpret_cast<NvGtkFadeBin*>(widget);
  GtkNodeView* v = self->view;
#if GTK_CHECK_VERSION(4, 10, 0)
  if (v != nullptr && v->fading_edge_length > 0.0f && v->widget != nullptr && GTK_IS_SCROLLED_WINDOW(v->widget)) {
    GtkScrolledWindow* sw = GTK_SCROLLED_WINDOW(v->widget);
    GtkAdjustment *ha = gtk_scrolled_window_get_hadjustment(sw), *va = gtk_scrolled_window_get_vadjustment(sw);
    const float sx = ha ? static_cast<float>(gtk_adjustment_get_value(ha)) : 0.0f;
    const float sy = va ? static_cast<float>(gtk_adjustment_get_value(va)) : 0.0f;
    const float vw = ha ? static_cast<float>(gtk_adjustment_get_page_size(ha)) : 0.0f;
    const float vh = va ? static_cast<float>(gtk_adjustment_get_page_size(va)) : 0.0f;
    const float cw = ha ? static_cast<float>(gtk_adjustment_get_upper(ha)) : 0.0f;
    const float ch = va ? static_cast<float>(gtk_adjustment_get_upper(va)) : 0.0f;
    const bool allow_x = v->scroll_axes == NV_SCROLL_AXES_HORIZONTAL || v->scroll_axes == NV_SCROLL_AXES_BOTH;
    const bool allow_y = v->scroll_axes == NV_SCROLL_AXES_VERTICAL || v->scroll_axes == NV_SCROLL_AXES_BOTH;
    const host::ScrollFadingStops stops =
        host::resolve_scroll_fading_stops(sx, sy, cw, ch, vw, vh, v->fading_edge_length, allow_x, allow_y);
    if (stops.x || stops.y) {
      const graphene_rect_t vp = GRAPHENE_RECT_INIT(sx, sy, vw, vh);
      auto push_axis = [&](const host::FadingEdgeStops& st, bool horiz) {
        GskColorStop gs[4];
        for (int k = 0; k < 4; ++k) gs[k] = GskColorStop{st.positions[k], GdkRGBA{0.0f, 0.0f, 0.0f, st.alphas[k]}};
        const graphene_point_t p0 = GRAPHENE_POINT_INIT(sx, sy);
        const graphene_point_t p1 = horiz ? GRAPHENE_POINT_INIT(sx + vw, sy) : GRAPHENE_POINT_INIT(sx, sy + vh);
        gtk_snapshot_push_mask(snapshot, GSK_MASK_MODE_ALPHA);
        gtk_snapshot_append_linear_gradient(snapshot, &vp, &p0, &p1, gs, 4);
        gtk_snapshot_pop(snapshot);
      };
      if (stops.y) push_axis(*stops.y, false);
      if (stops.x) push_axis(*stops.x, true);
      GTK_WIDGET_CLASS(nv_gtk_fade_bin_parent_class)->snapshot(widget, snapshot);
      if (stops.x) gtk_snapshot_pop(snapshot);
      if (stops.y) gtk_snapshot_pop(snapshot);
      return;
    }
  }
#endif
  GTK_WIDGET_CLASS(nv_gtk_fade_bin_parent_class)->snapshot(widget, snapshot);
}

void nv_gtk_fade_bin_class_init(NvGtkFadeBinClass* klass) {
  G_OBJECT_CLASS(klass)->dispose = &nv_gtk_fade_bin_dispose;
  GTK_WIDGET_CLASS(klass)->snapshot = &nv_gtk_fade_bin_snapshot;
}

void nv_gtk_fade_bin_init(NvGtkFadeBin* self) {
  self->view = nullptr;
  gtk_widget_set_layout_manager(GTK_WIDGET(self), gtk_bin_layout_new());
}

// `GtkFixed` subclass whose `snapshot` routes every child through `snapshot_masked_child`, so
// `clip-path` and continuous squircles mask CSS backgrounds, borders, and content across all
// widget kinds (`Fixed`, `Label`, `Scrolled`, `NativeComponent`).
struct NvGtkMaskFixed {
  GtkFixed parent_instance;
};
struct NvGtkMaskFixedClass {
  GtkFixedClass parent_class;
};
G_DEFINE_TYPE(NvGtkMaskFixed, nv_gtk_mask_fixed, GTK_TYPE_FIXED)

void nv_gtk_mask_fixed_snapshot(GtkWidget* widget, GtkSnapshot* snapshot) {
  for (GtkWidget* child = gtk_widget_get_first_child(widget); child != nullptr;
       child = gtk_widget_get_next_sibling(child)) {
    gtk_internal::snapshot_masked_child(widget, child, snapshot);
  }
}

void nv_gtk_mask_fixed_class_init(NvGtkMaskFixedClass* klass) {
  GTK_WIDGET_CLASS(klass)->snapshot = &nv_gtk_mask_fixed_snapshot;
}

void nv_gtk_mask_fixed_init(NvGtkMaskFixed*) {}

#if GTK_CHECK_VERSION(4, 14, 0)
GskPath* build_squircle_gsk_path(float ox, float oy, float fw, float fh, float radius) {
  GskPathBuilder* pb = gsk_path_builder_new();
  host::emit_continuous_rrect(
      ox, oy, fw, fh, radius,
      [&](float x, float y) { gsk_path_builder_move_to(pb, x, y); },
      [&](float x, float y) { gsk_path_builder_line_to(pb, x, y); },
      [&](float c1x, float c1y, float c2x, float c2y, float x, float y) {
        gsk_path_builder_cubic_to(pb, c1x, c1y, c2x, c2y, x, y);
      },
      [&]() { gsk_path_builder_close(pb); });
  return gsk_path_builder_free_to_path(pb);
}

void push_gsk_path_mask(GtkSnapshot* snapshot, GskPath* path, GskFillRule rule, int& pushed) {
  const GdkRGBA opaque{0.0f, 0.0f, 0.0f, 1.0f};
  gtk_snapshot_push_mask(snapshot, GSK_MASK_MODE_ALPHA);
  if (path != nullptr && !gsk_path_is_empty(path)) {
    gtk_snapshot_append_fill(snapshot, path, rule, &opaque);
  }
  gtk_snapshot_pop(snapshot);
  if (path != nullptr) gsk_path_unref(path);
  ++pushed;
}

GskPath* build_box_shape_gsk_path(std::span<const uint8_t> bytes, float ox, float oy, float fw, float fh,
                                  float inset_px) {
  GskPathBuilder* pb = gsk_path_builder_new();
  (void)host::resolve_box_shape(
      bytes, ox, oy, fw, fh, inset_px, [&](uint8_t verb, const float* c) {
        switch (verb) {
          case NV_PATH_VERB_MOVE_TO: gsk_path_builder_move_to(pb, c[0], c[1]); break;
          case NV_PATH_VERB_LINE_TO: gsk_path_builder_line_to(pb, c[0], c[1]); break;
          case NV_PATH_VERB_CUBIC_TO: gsk_path_builder_cubic_to(pb, c[0], c[1], c[2], c[3], c[4], c[5]); break;
          case NV_PATH_VERB_CLOSE: gsk_path_builder_close(pb); break;
          default: break;
        }
      });
  return gsk_path_builder_free_to_path(pb);
}
#endif

bool append_box_shape_cairo_path(cairo_t* cr, std::span<const uint8_t> bytes, float ox, float oy, float fw, float fh,
                                 float inset_px) {
  uint32_t verbs = 0u;
  const bool ok = host::resolve_box_shape(bytes, ox, oy, fw, fh, inset_px, [&](uint8_t verb, const float* c) {
    ++verbs;
    switch (verb) {
      case NV_PATH_VERB_MOVE_TO: cairo_move_to(cr, c[0], c[1]); break;
      case NV_PATH_VERB_LINE_TO: cairo_line_to(cr, c[0], c[1]); break;
      case NV_PATH_VERB_CUBIC_TO: cairo_curve_to(cr, c[0], c[1], c[2], c[3], c[4], c[5]); break;
      case NV_PATH_VERB_CLOSE: cairo_close_path(cr); break;
      default: break;
    }
  });
  return ok && verbs > 0u;
}

void set_cairo_rgba(cairo_t* cr, uint32_t rgba) noexcept {
  cairo_set_source_rgba(cr, static_cast<double>((rgba >> 0u) & 0xFFu) / 255.0,
                        static_cast<double>((rgba >> 8u) & 0xFFu) / 255.0,
                        static_cast<double>((rgba >> 16u) & 0xFFu) / 255.0,
                        static_cast<double>((rgba >> 24u) & 0xFFu) / 255.0);
}

void push_box_shape_clip_mask(GtkSnapshot* snapshot, std::span<const uint8_t> bytes, const graphene_rect_t& box,
                              float inset_px, int& pushed);

#if GTK_CHECK_VERSION(4, 10, 0)
void append_conic_gradient(GtkSnapshot* snapshot, const host::BackgroundFill& fill, const graphene_rect_t& bounds) {
  std::vector<GskColorStop> stops;
  stops.reserve(fill.stops.size());
  for (const auto& s : fill.stops) {
    stops.push_back(GskColorStop{
        std::clamp(s.offset, 0.0f, 1.0f),
        GdkRGBA{static_cast<float>((s.color >> 0u) & 0xFFu) / 255.0f,
                static_cast<float>((s.color >> 8u) & 0xFFu) / 255.0f,
                static_cast<float>((s.color >> 16u) & 0xFFu) / 255.0f,
                static_cast<float>((s.color >> 24u) & 0xFFu) / 255.0f},
    });
  }
  const graphene_point_t center = GRAPHENE_POINT_INIT(
      bounds.origin.x + fill.center_x * bounds.size.width,
      bounds.origin.y + fill.center_y * bounds.size.height);
  constexpr float kRadToDeg = 180.0f / 3.14159265358979323846f;
  gtk_snapshot_append_conic_gradient(snapshot, &bounds, &center, fill.start_angle_rad * kRadToDeg,
                                     stops.data(), stops.size());
}
#endif

void paint_label_dashed_decorations(GtkSnapshot* snapshot, GtkWidget* child, const GtkNodeView& v,
                                    const graphene_rect_t& bounds) {
  if (!GTK_IS_LABEL(child)) return;
  PangoLayout* pl = gtk_label_get_layout(GTK_LABEL(child));
  if (pl == nullptr) return;
  int lo_x = 0, lo_y = 0;
  gtk_label_get_layout_offsets(GTK_LABEL(child), &lo_x, &lo_y);
  cairo_t* cr = gtk_snapshot_append_cairo(snapshot, &bounds);
  set_cairo_rgba(cr, v.text_rgba);
  const double thick = 1.25;
  cairo_set_line_width(cr, thick);
  const double dash[2] = {v.text_decoration_style == NV_TEXT_DECORATION_STYLE_DOTTED ? thick : thick * 4.0,
                          v.text_decoration_style == NV_TEXT_DECORATION_STYLE_DOTTED ? thick * 1.6 : thick * 2.0};
  cairo_set_dash(cr, dash, 2, 0.0);
  PangoLayoutIter* iter = pango_layout_get_iter(pl);
  do {
    PangoRectangle lr{};
    pango_layout_iter_get_line_extents(iter, nullptr, &lr);
    const double x0 = bounds.origin.x + lo_x + static_cast<double>(lr.x) / PANGO_SCALE;
    const double x1 = x0 + static_cast<double>(lr.width) / PANGO_SCALE;
    if (x1 <= x0) continue;
    const double top = bounds.origin.y + lo_y + static_cast<double>(lr.y) / PANGO_SCALE;
    const double base = bounds.origin.y + lo_y + static_cast<double>(pango_layout_iter_get_baseline(iter)) / PANGO_SCALE;
    if ((v.text_decoration & NV_TEXT_DECORATION_UNDERLINE) != 0u) {
      cairo_move_to(cr, x0, base + thick * 1.6); cairo_line_to(cr, x1, base + thick * 1.6); cairo_stroke(cr);
    }
    if ((v.text_decoration & NV_TEXT_DECORATION_OVERLINE) != 0u) {
      cairo_move_to(cr, x0, top + thick * 0.8); cairo_line_to(cr, x1, top + thick * 0.8); cairo_stroke(cr);
    }
    if ((v.text_decoration & NV_TEXT_DECORATION_LINE_THROUGH) != 0u) {
      cairo_move_to(cr, x0, (top + base) * 0.55); cairo_line_to(cr, x1, (top + base) * 0.55); cairo_stroke(cr);
    }
  } while (pango_layout_iter_next_line(iter));
  pango_layout_iter_free(iter);
  cairo_destroy(cr);
}

void paint_box_shape_background(GtkSnapshot* snapshot, const GtkNodeView& v, const graphene_rect_t& bounds) {
  const auto& bg_fill = v.background_fill;
  const bool has_fill_res = bg_fill.has_value();
  if (!has_fill_res && (v.background_rgba >> 24u) == 0u) return;
#if GTK_CHECK_VERSION(4, 10, 0)
  if (has_fill_res && bg_fill->kind == host::BackgroundFill::Kind::Conic && bg_fill->stops.size() >= 2u) {
    int mask_pushed = 0;
    push_box_shape_clip_mask(snapshot, v.border_shape_bytes, bounds, 0.0f, mask_pushed);
    append_conic_gradient(snapshot, *bg_fill, bounds);
    while (mask_pushed-- > 0) gtk_snapshot_pop(snapshot);
    return;
  }
#endif
  cairo_t* cr = gtk_snapshot_append_cairo(snapshot, &bounds);
  cairo_save(cr);
  cairo_set_fill_rule(cr, CAIRO_FILL_RULE_EVEN_ODD);
  if (append_box_shape_cairo_path(cr, v.border_shape_bytes, bounds.origin.x, bounds.origin.y, bounds.size.width,
                                  bounds.size.height, 0.0f)) {
    bool painted = false;
    if (has_fill_res) {
      switch (bg_fill->kind) {
        case host::BackgroundFill::Kind::Solid:
          if ((bg_fill->solid_rgba >> 24u) != 0u) { set_cairo_rgba(cr, bg_fill->solid_rgba); painted = true; }
          break;
        case host::BackgroundFill::Kind::WideSolid:
          if (bg_fill->wide_solid.is_visible()) {
            const auto c = host::wide_color_to_srgb_gamut_mapped(bg_fill->wide_solid);
            cairo_set_source_rgba(cr, c[0], c[1], c[2], c[3]);
            painted = true;
          }
          break;
        case host::BackgroundFill::Kind::Linear:
          if (bg_fill->stops.size() >= 2u) {
            constexpr double kDegToRad = 3.14159265358979323846 / 180.0;
            const double rad = static_cast<double>(bg_fill->angle_deg) * kDegToRad;
            const double dx = std::sin(rad), dy = -std::cos(rad);
            const double half = 0.5 * (std::abs(bounds.size.width * dx) + std::abs(bounds.size.height * dy));
            const double cx = bounds.origin.x + bounds.size.width * 0.5;
            const double cy = bounds.origin.y + bounds.size.height * 0.5;
            cairo_pattern_t* pat =
                cairo_pattern_create_linear(cx - dx * half, cy - dy * half, cx + dx * half, cy + dy * half);
            for (const auto& s : bg_fill->stops) {
              cairo_pattern_add_color_stop_rgba(pat, std::clamp(static_cast<double>(s.offset), 0.0, 1.0),
                                                static_cast<double>((s.color >> 0u) & 0xFFu) / 255.0,
                                                static_cast<double>((s.color >> 8u) & 0xFFu) / 255.0,
                                                static_cast<double>((s.color >> 16u) & 0xFFu) / 255.0,
                                                static_cast<double>((s.color >> 24u) & 0xFFu) / 255.0);
            }
            cairo_set_source(cr, pat);
            cairo_fill(cr);
            cairo_pattern_destroy(pat);
            painted = false;
          }
          break;
        case host::BackgroundFill::Kind::Radial:
          if (bg_fill->stops.size() >= 2u) {
            const double cx = bounds.origin.x + static_cast<double>(bg_fill->center_x) * bounds.size.width;
            const double cy = bounds.origin.y + static_cast<double>(bg_fill->center_y) * bounds.size.height;
            const double r =
                std::max(1e-3, static_cast<double>(bg_fill->radius) * std::max(bounds.size.width, bounds.size.height) * 0.5);
            cairo_pattern_t* pat = cairo_pattern_create_radial(cx, cy, 0.0, cx, cy, r);
            for (const auto& s : bg_fill->stops) {
              cairo_pattern_add_color_stop_rgba(pat, std::clamp(static_cast<double>(s.offset), 0.0, 1.0),
                                                static_cast<double>((s.color >> 0u) & 0xFFu) / 255.0,
                                                static_cast<double>((s.color >> 8u) & 0xFFu) / 255.0,
                                                static_cast<double>((s.color >> 16u) & 0xFFu) / 255.0,
                                                static_cast<double>((s.color >> 24u) & 0xFFu) / 255.0);
            }
            cairo_set_source(cr, pat);
            cairo_fill(cr);
            cairo_pattern_destroy(pat);
            painted = false;
          }
          break;
        case host::BackgroundFill::Kind::Conic:
          if (!bg_fill->stops.empty()) { set_cairo_rgba(cr, bg_fill->stops.front().color); painted = true; }
          break;
      }
    } else if ((v.background_rgba >> 24u) != 0u) {
      set_cairo_rgba(cr, v.background_rgba);
      painted = true;
    }
    if (painted) cairo_fill(cr);
  }
  cairo_restore(cr);
  cairo_destroy(cr);
}

void paint_box_shape_inner_stroke(GtkSnapshot* snapshot, std::span<const uint8_t> bytes, const graphene_rect_t& box,
                                  const graphene_rect_t& clip_bounds, float inset_px, float stroke_width,
                                  uint32_t rgba, uint8_t style = NV_BORDER_STYLE_SOLID) {
  if (!(stroke_width > 0.0f) || (rgba >> 24u) == 0u || style == NV_BORDER_STYLE_NONE) return;
  if (style == NV_BORDER_STYLE_DOUBLE && stroke_width >= 3.0f) {
    const float band = stroke_width / 3.0f;
    paint_box_shape_inner_stroke(snapshot, bytes, box, clip_bounds, inset_px, band, rgba, NV_BORDER_STYLE_SOLID);
    paint_box_shape_inner_stroke(snapshot, bytes, box, clip_bounds, inset_px + 2.0f * band, band, rgba, NV_BORDER_STYLE_SOLID);
    return;
  }
  cairo_t* cr = gtk_snapshot_append_cairo(snapshot, &clip_bounds);
  cairo_save(cr);
  cairo_set_fill_rule(cr, CAIRO_FILL_RULE_EVEN_ODD);
  if (append_box_shape_cairo_path(cr, bytes, box.origin.x, box.origin.y, box.size.width, box.size.height, inset_px)) {
    cairo_clip_preserve(cr);
    set_cairo_rgba(cr, rgba);
    cairo_set_line_width(cr, 2.0 * static_cast<double>(stroke_width));
    cairo_set_line_join(cr, CAIRO_LINE_JOIN_ROUND);
    if (style == NV_BORDER_STYLE_DASHED || style == NV_BORDER_STYLE_DOTTED) {
      const auto pat = host::border_dash_pattern(style, stroke_width);
      const double d[2] = {pat[0], pat[1]};
      cairo_set_dash(cr, d, 2, 0.0);
      if (style == NV_BORDER_STYLE_DOTTED) cairo_set_line_cap(cr, CAIRO_LINE_CAP_ROUND);
    }
    cairo_stroke(cr);
  }
  cairo_restore(cr);
  cairo_destroy(cr);
}

/// Paints `v`'s outer (`inset == false`) or inset shadows along its `border_shape`. Each shadow is
/// a GSK shadow node of a solid shape drawn `shift` px off to the left (its own pixels fall outside
/// the mask), masked to everything around the border box (outer) or to the padding shape (inset).
void paint_box_shape_shadows(GtkSnapshot* snapshot, const GtkNodeView& v, const graphene_rect_t& box, float bw,
                             bool inset) {
#if GTK_CHECK_VERSION(4, 10, 0)
  const float ox = box.origin.x, oy = box.origin.y, fw = box.size.width, fh = box.size.height;
  for (auto it = v.box_shadows.rbegin(); it != v.box_shadows.rend(); ++it) {  // first paints on top
    const host::BoxShadow& s = *it;
    if (s.inset != inset || (s.color >> 24u) == 0u) continue;
    const float reach = std::max(0.0f, s.blur_radius) * host::kBoxShadowExtentPerBlur + std::fabs(s.spread_radius) +
                        std::fabs(s.offset_x) + std::fabs(s.offset_y) + 2.0f;
    const graphene_rect_t area = GRAPHENE_RECT_INIT(ox - reach, oy - reach, fw + 2.0f * reach, fh + 2.0f * reach);
    const float shift = area.size.width + 16.0f;
    gtk_snapshot_push_mask(snapshot, GSK_MASK_MODE_ALPHA);
    cairo_t* mask = gtk_snapshot_append_cairo(snapshot, &area);
    cairo_set_fill_rule(mask, CAIRO_FILL_RULE_EVEN_ODD);
    if (!inset) cairo_rectangle(mask, area.origin.x, area.origin.y, area.size.width, area.size.height);
    (void)append_box_shape_cairo_path(mask, v.border_shape_bytes, ox, oy, fw, fh, inset ? bw : 0.0f);
    cairo_set_source_rgba(mask, 0.0, 0.0, 0.0, 1.0);
    cairo_fill(mask);
    cairo_destroy(mask);
    gtk_snapshot_pop(snapshot);
    const GskShadow shadow{
        GdkRGBA{static_cast<float>((s.color >> 0u) & 0xFFu) / 255.0f, static_cast<float>((s.color >> 8u) & 0xFFu) / 255.0f,
                static_cast<float>((s.color >> 16u) & 0xFFu) / 255.0f,
                static_cast<float>((s.color >> 24u) & 0xFFu) / 255.0f},
        s.offset_x + shift, s.offset_y, std::max(0.0f, s.blur_radius)};
    gtk_snapshot_push_shadow(snapshot, &shadow, 1u);
    const graphene_rect_t cast_area =
        GRAPHENE_RECT_INIT(area.origin.x - shift, area.origin.y, area.size.width, area.size.height);
    cairo_t* cr = gtk_snapshot_append_cairo(snapshot, &cast_area);
    cairo_set_fill_rule(cr, CAIRO_FILL_RULE_EVEN_ODD);
    // Outer: the spread-grown shape. Inset: a frame around the spread-shrunk padding shape.
    if (inset) cairo_rectangle(cr, cast_area.origin.x, cast_area.origin.y, cast_area.size.width, cast_area.size.height);
    (void)append_box_shape_cairo_path(cr, v.border_shape_bytes, ox - shift, oy, fw, fh,
                                      inset ? bw + s.spread_radius : -s.spread_radius);
    cairo_set_source_rgba(cr, 0.0, 0.0, 0.0, 1.0);
    cairo_fill(cr);
    cairo_destroy(cr);
    gtk_snapshot_pop(snapshot);  // shadow
    gtk_snapshot_pop(snapshot);  // mask
  }
#else
  (void)snapshot;
  (void)v;
  (void)box;
  (void)bw;
  (void)inset;
#endif
}

void push_box_shape_clip_mask(GtkSnapshot* snapshot, std::span<const uint8_t> bytes, const graphene_rect_t& box,
                              float inset_px, int& pushed) {
#if GTK_CHECK_VERSION(4, 14, 0)
  push_gsk_path_mask(snapshot,
                     build_box_shape_gsk_path(bytes, box.origin.x, box.origin.y, box.size.width, box.size.height, inset_px),
                     GSK_FILL_RULE_EVEN_ODD, pushed);
#elif GTK_CHECK_VERSION(4, 10, 0)
  gtk_snapshot_push_mask(snapshot, GSK_MASK_MODE_ALPHA);
  cairo_t* cr = gtk_snapshot_append_cairo(snapshot, &box);
  cairo_set_fill_rule(cr, CAIRO_FILL_RULE_EVEN_ODD);
  if (append_box_shape_cairo_path(cr, bytes, box.origin.x, box.origin.y, box.size.width, box.size.height, inset_px)) {
    cairo_set_source_rgba(cr, 0.0, 0.0, 0.0, 1.0);
    cairo_fill(cr);
  }
  cairo_destroy(cr);
  gtk_snapshot_pop(snapshot);
  ++pushed;
#else
  (void)snapshot;
  (void)bytes;
  (void)box;
  (void)inset_px;
  (void)pushed;
#endif
}

}  // namespace

namespace gtk_internal {

GtkWidget* new_fade_bin(GtkNodeView* view) {
  GtkWidget* bin = GTK_WIDGET(g_object_new(nv_gtk_fade_bin_get_type(), nullptr));
  reinterpret_cast<NvGtkFadeBin*>(bin)->view = view;
  return bin;
}

void detach_fade_bin(GtkWidget* bin) noexcept {
  if (bin != nullptr) reinterpret_cast<NvGtkFadeBin*>(bin)->view = nullptr;
}

GtkWidget* new_mask_fixed() {
  return GTK_WIDGET(g_object_new(nv_gtk_mask_fixed_get_type(), nullptr));
}

void snapshot_masked_child_unfiltered(GtkWidget* parent, GtkWidget* child, GtkSnapshot* snapshot) {
  const auto* v = static_cast<const GtkNodeView*>(g_object_get_data(G_OBJECT(child), kViewKey));
  const bool has_clip_path = v != nullptr && host::box_shape_active(v->clip_path_bytes);
  const bool has_box_shape = v != nullptr && host::box_shape_active(v->border_shape_bytes);
  const bool has_squircle =
      !has_box_shape && v != nullptr && v->corner_curve == NV_CORNER_CURVE_CONTINUOUS && v->border_radius > 0.0f;
  const bool has_conic = !has_box_shape && v != nullptr && v->background_fill.has_value() &&
                         v->background_fill->kind == host::BackgroundFill::Kind::Conic &&
                         v->background_fill->stops.size() >= 2u;
  const bool has_dashed_deco = v != nullptr && v->kind == WidgetKind::Label && v->text_decoration != 0u &&
                               (v->text_decoration_style == NV_TEXT_DECORATION_STYLE_DOTTED ||
                                v->text_decoration_style == NV_TEXT_DECORATION_STYLE_DASHED);
  if (!has_clip_path && !has_box_shape && !has_squircle && !has_conic && !has_dashed_deco) {
    gtk_widget_snapshot_child(parent, child, snapshot);
    return;
  }
  graphene_rect_t bounds{};
  if (!gtk_widget_compute_bounds(child, parent, &bounds) || !(bounds.size.width > 0.0f) || !(bounds.size.height > 0.0f)) {
    if (!has_clip_path) gtk_widget_snapshot_child(parent, child, snapshot);
    return;
  }
  const float ox = bounds.origin.x, oy = bounds.origin.y;
  const float fw = bounds.size.width, fh = bounds.size.height;
  int pushed = 0;
#if GTK_CHECK_VERSION(4, 14, 0)
  if (has_clip_path) {
    push_gsk_path_mask(snapshot, build_box_shape_gsk_path(v->clip_path_bytes, ox, oy, fw, fh, 0.0f),
                       GSK_FILL_RULE_EVEN_ODD, pushed);
  }
#endif
  if (has_box_shape) {
    const host::ResolvedSideBorder& s0 = v->resolved_borders.sides[0];
    const float bw = s0.visible() ? std::min(s0.width, std::min(fw, fh) * 0.5f) : 0.0f;
    paint_box_shape_shadows(snapshot, *v, bounds, bw, false);
    paint_box_shape_background(snapshot, *v, bounds);
    paint_box_shape_shadows(snapshot, *v, bounds, bw, true);
    int child_clip = 0;
    if (v->clips_overflow) push_box_shape_clip_mask(snapshot, v->border_shape_bytes, bounds, bw, child_clip);
    gtk_widget_snapshot_child(parent, child, snapshot);
    while (child_clip-- > 0) gtk_snapshot_pop(snapshot);
    if (bw > 0.0f) {
      paint_box_shape_inner_stroke(snapshot, v->border_shape_bytes, bounds, bounds, 0.0f, bw, s0.color, s0.style);
    }
    if (v->resolved_borders.has_visible_ring()) {
      const host::ResolvedRing& rg = v->resolved_borders.ring;
      const float off = rg.offset_width > 0.0f ? rg.offset_width : 0.0f;
      if (rg.inset) {
        if (off > 0.0f && (rg.offset_color >> 24u) != 0u) {
          paint_box_shape_inner_stroke(snapshot, v->border_shape_bytes, bounds, bounds, 0.0f, off, rg.offset_color);
        }
        paint_box_shape_inner_stroke(snapshot, v->border_shape_bytes, bounds, bounds, off, rg.width, rg.color);
      } else {
        const float pad = off + rg.width + 2.0f;
        const graphene_rect_t rbounds = GRAPHENE_RECT_INIT(ox - pad, oy - pad, fw + 2.0f * pad, fh + 2.0f * pad);
        if (off > 0.0f && (rg.offset_color >> 24u) != 0u) {
          paint_box_shape_inner_stroke(snapshot, v->border_shape_bytes, bounds, rbounds, -off, off, rg.offset_color);
        }
        paint_box_shape_inner_stroke(snapshot, v->border_shape_bytes, bounds, rbounds, -(off + rg.width), rg.width, rg.color);
      }
    }
    if (v->outline_style != NV_BORDER_STYLE_NONE && v->outline_width > 0.0f && (v->outline_color >> 24u) != 0u) {
      const float ow = v->outline_width;
      const float off = std::isfinite(v->outline_offset) ? v->outline_offset : 0.0f;
      const float pad = std::max(0.0f, off + ow) + ow + 2.0f;
      const graphene_rect_t obounds = GRAPHENE_RECT_INIT(ox - pad, oy - pad, fw + 2.0f * pad, fh + 2.0f * pad);
      paint_box_shape_inner_stroke(snapshot, v->border_shape_bytes, bounds, obounds, -(off + ow), ow,
                                   v->outline_color, v->outline_style);
    }
    while (pushed-- > 0) gtk_snapshot_pop(snapshot);
    return;
  }
#if GTK_CHECK_VERSION(4, 14, 0)
  if (has_squircle) {
    push_gsk_path_mask(snapshot, build_squircle_gsk_path(ox, oy, fw, fh, v->border_radius), GSK_FILL_RULE_WINDING,
                       pushed);
  }
#endif
#if GTK_CHECK_VERSION(4, 10, 0)
  if (has_conic) {
    if (!has_squircle && v->border_radius > 0.0f) {
      GskRoundedRect rr{};
      gsk_rounded_rect_init_from_rect(&rr, &bounds, std::min(v->border_radius, std::min(fw, fh) * 0.5f));
      gtk_snapshot_push_rounded_clip(snapshot, &rr);
      append_conic_gradient(snapshot, *v->background_fill, bounds);
      gtk_snapshot_pop(snapshot);
    } else {
      append_conic_gradient(snapshot, *v->background_fill, bounds);
    }
  }
#endif
  gtk_widget_snapshot_child(parent, child, snapshot);
  if (has_dashed_deco) paint_label_dashed_decorations(snapshot, child, *v, bounds);
#if GTK_CHECK_VERSION(4, 14, 0)
  if (has_squircle && v->resolved_borders.sides[0].visible()) {
    const host::ResolvedSideBorder& s0 = v->resolved_borders.sides[0];
    const float bw = std::min(s0.width, std::min(fw, fh) * 0.5f);
    const GdkRGBA rgba{
        static_cast<float>((s0.color >> 0u) & 0xFFu) / 255.0f,
        static_cast<float>((s0.color >> 8u) & 0xFFu) / 255.0f,
        static_cast<float>((s0.color >> 16u) & 0xFFu) / 255.0f,
        static_cast<float>((s0.color >> 24u) & 0xFFu) / 255.0f,
    };
    const auto stroke_squircle = [&](float inset, float sw) {
      const float iw = fw - 2.0f * inset, ih = fh - 2.0f * inset;
      if (!(sw > 0.0f) || !(iw > 0.0f) || !(ih > 0.0f)) return;
      GskPath* bp = build_squircle_gsk_path(ox + inset, oy + inset, iw, ih, std::max(0.0f, v->border_radius - inset));
      GskStroke* stroke = gsk_stroke_new(sw);
      if (s0.style == NV_BORDER_STYLE_DASHED || s0.style == NV_BORDER_STYLE_DOTTED) {
        const auto pat = host::border_dash_pattern(s0.style, sw);
        gsk_stroke_set_dash(stroke, pat.data(), 2u);
        if (s0.style == NV_BORDER_STYLE_DOTTED) gsk_stroke_set_line_cap(stroke, GSK_LINE_CAP_ROUND);
      }
      gtk_snapshot_append_stroke(snapshot, bp, stroke, &rgba);
      gsk_path_unref(bp);
      gsk_stroke_free(stroke);
    };
    if (s0.style == NV_BORDER_STYLE_DOUBLE && bw >= 3.0f) {
      const float band = bw / 3.0f;
      stroke_squircle(band * 0.5f, band);
      stroke_squircle(bw - band * 0.5f, band);
    } else if (bw > 0.0f) {
      stroke_squircle(bw * 0.5f, bw);
    }
  }
#endif
  while (pushed-- > 0) gtk_snapshot_pop(snapshot);
}

bool view_contains_point(const GtkNodeView* v, GtkWidget* widget, double x, double y) noexcept {
  if (v == nullptr || widget == nullptr) return true;
  const graphene_point_t pt = GRAPHENE_POINT_INIT(static_cast<float>(x), static_cast<float>(y));
  for (GtkWidget* cur = widget; cur != nullptr; cur = gtk_widget_get_parent(cur)) {
    const auto* cv = static_cast<const GtkNodeView*>(g_object_get_data(G_OBJECT(cur), kViewKey));
    if (cv == nullptr) continue;
    const bool has_clip = host::box_shape_active(cv->clip_path_bytes);
    const bool has_shape = host::box_shape_active(cv->border_shape_bytes);
    if (!has_clip && !has_shape) continue;
    graphene_point_t local = pt;
    if (cur != widget && !gtk_widget_compute_point(widget, cur, &pt, &local)) return false;
    const float w = static_cast<float>(gtk_widget_get_width(cur));
    const float h = static_cast<float>(gtk_widget_get_height(cur));
    if (has_clip && !host::box_shape_contains_point(cv->clip_path_bytes, local.x, local.y, w, h)) return false;
    if (has_shape && (cur == widget || cv->clips_overflow) &&
        !host::box_shape_contains_point(cv->border_shape_bytes, local.x, local.y, w, h)) {
      return false;
    }
  }
  return true;
}

}  // namespace gtk_internal

}  // namespace nv::gtk

namespace nv::gtk::gtk_internal {

/// Pushes the lowered `Visual::filter` stages of `stages` (stage 0 applies first, so it is pushed
/// last / innermost): `gtk_snapshot_push_blur` (GSK radius = 2 sigma), `push_color_matrix`
/// (unpremultiplied, offset in 0..1; graphene applies row vectors, so the 4x5 matrix goes in
/// transposed), and `push_shadow`. Returns the pushes to pop.
static int push_filter_stages(GtkSnapshot* snapshot, const host::FilterStages& stages) {
  int pushed = 0;
  for (uint32_t i = stages.count; i-- > 0;) {
    const host::FilterStage& s = stages.items[i];
    if (s.kind == NV_FILTER_STAGE_BLUR) {
      gtk_snapshot_push_blur(snapshot, 2.0 * static_cast<double>(s.f[0]));
    } else if (s.kind == NV_FILTER_STAGE_MATRIX) {
      float t[16];
      for (int row = 0; row < 4; ++row) {
        for (int col = 0; col < 4; ++col) t[col * 4 + row] = s.f[row * 5 + col];
      }
      graphene_matrix_t m;
      graphene_matrix_init_from_float(&m, t);
      graphene_vec4_t offset;
      graphene_vec4_init(&offset, s.f[4], s.f[9], s.f[14], s.f[19]);
      gtk_snapshot_push_color_matrix(snapshot, &m, &offset);
    } else if (s.kind == NV_FILTER_STAGE_DROP_SHADOW) {
      const GskShadow shadow{GdkRGBA{s.r(), s.g(), s.b(), s.a()}, s.f[0], s.f[1], 2.0f * s.f[2]};
      gtk_snapshot_push_shadow(snapshot, &shadow, 1);
    } else {
      continue;  // GSK has no morphology or directional blur node
    }
    ++pushed;
  }
  return pushed;
}

void snapshot_masked_child(GtkWidget* parent, GtkWidget* child, GtkSnapshot* snapshot) {
  const auto* v = static_cast<const GtkNodeView*>(g_object_get_data(G_OBJECT(child), kViewKey));
  if (v == nullptr || v->filter.empty()) {
    snapshot_masked_child_unfiltered(parent, child, snapshot);
    return;
  }
  int pushed = push_filter_stages(snapshot, v->filter);
  snapshot_masked_child_unfiltered(parent, child, snapshot);
  while (pushed-- > 0) gtk_snapshot_pop(snapshot);
}

}  // namespace nv::gtk::gtk_internal
