// GTK4 snapshot masking (`clip-path` with EvenOdd/NonZero `nv.res.box_shape` paths, G2 continuous
// squircles with stroked borders) and scroll `fading_edge_length` masking, split out of `Reconciler.cpp`.
#include <nv/gtk/internal.hpp>

#include <nv/host/box_shape.hpp>
#include <nv/host/mask_cutout.hpp>

#include <algorithm>
#include <cmath>

namespace nv::gtk {

namespace {

struct NvGtkFadeBin { GtkWidget parent_instance; GtkNodeView* view; };
struct NvGtkFadeBinClass { GtkWidgetClass parent_class; };
G_DEFINE_TYPE(NvGtkFadeBin, nv_gtk_fade_bin, GTK_TYPE_WIDGET)

void nv_gtk_fade_bin_dispose(GObject* object) {
  reinterpret_cast<NvGtkFadeBin*>(object)->view = nullptr;
  while (GtkWidget* child = gtk_widget_get_first_child(GTK_WIDGET(object))) gtk_widget_unparent(child);
  G_OBJECT_CLASS(nv_gtk_fade_bin_parent_class)->dispose(object);
}

void nv_gtk_fade_bin_snapshot(GtkWidget* widget, GtkSnapshot* snapshot) {
#if NV_GTK_CHECK_VERSION(4, 10, 0)
  GtkNodeView* v = reinterpret_cast<NvGtkFadeBin*>(widget)->view;
  if (v != nullptr && v->fading_edge_length > 0.0f && v->widget != nullptr && GTK_IS_SCROLLED_WINDOW(v->widget)) {
    GtkScrolledWindow* sw = GTK_SCROLLED_WINDOW(v->widget);
    GtkAdjustment *ha = gtk_scrolled_window_get_hadjustment(sw), *va = gtk_scrolled_window_get_vadjustment(sw);
    const float sx = ha ? static_cast<float>(gtk_adjustment_get_value(ha)) : 0.0f, sy = va ? static_cast<float>(gtk_adjustment_get_value(va)) : 0.0f;
    const float vw = ha ? static_cast<float>(gtk_adjustment_get_page_size(ha)) : 0.0f, vh = va ? static_cast<float>(gtk_adjustment_get_page_size(va)) : 0.0f;
    const float cw = ha ? static_cast<float>(gtk_adjustment_get_upper(ha)) : 0.0f, ch = va ? static_cast<float>(gtk_adjustment_get_upper(va)) : 0.0f;
    const auto stops = host::resolve_scroll_fading_stops(
        sx, sy, cw, ch, vw, vh, v->fading_edge_length,
        v->scroll_axes == NV_SCROLL_AXES_HORIZONTAL || v->scroll_axes == NV_SCROLL_AXES_BOTH,
        v->scroll_axes == NV_SCROLL_AXES_VERTICAL || v->scroll_axes == NV_SCROLL_AXES_BOTH);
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

struct NvGtkMaskFixed { GtkFixed parent_instance; };
struct NvGtkMaskFixedClass { GtkFixedClass parent_class; };
G_DEFINE_TYPE(NvGtkMaskFixed, nv_gtk_mask_fixed, GTK_TYPE_FIXED)
void nv_gtk_mask_fixed_snapshot(GtkWidget* widget, GtkSnapshot* snapshot) { gtk_internal::snapshot_children_with_blend(widget, snapshot); }
void nv_gtk_mask_fixed_class_init(NvGtkMaskFixedClass* klass) { GTK_WIDGET_CLASS(klass)->snapshot = &nv_gtk_mask_fixed_snapshot; }
void nv_gtk_mask_fixed_init(NvGtkMaskFixed*) {}

#if NV_GTK_CHECK_VERSION(4, 14, 0)
void push_gsk_path_mask(GtkSnapshot* snapshot, GskPath* path, GskFillRule rule, int& pushed) {
  const GdkRGBA opaque{0.0f, 0.0f, 0.0f, 1.0f};
  gtk_snapshot_push_mask(snapshot, GSK_MASK_MODE_ALPHA);
  if (path != nullptr && !gsk_path_is_empty(path)) gtk_snapshot_append_fill(snapshot, path, rule, &opaque);
  gtk_snapshot_pop(snapshot);
  if (path != nullptr) gsk_path_unref(path);
  ++pushed;
}
#endif

uint64_t g_pango_range_calls = 0u;

/// Populates `v.cached_line_spans` once per `(PangoLayout, serial, width, layout_offsets)` so
/// deferred backgrounds, behind-glyph lines, and strike-through share one Pango range pass and
/// steady-state repaints perform zero Pango range allocations.
void ensure_cached_line_spans(const GtkNodeView& v, PangoLayout* pl, int lo_x, int lo_y) {
  const guint serial = pango_layout_get_serial(pl);
  const int width = pango_layout_get_width(pl);
  if (v.cached_lines_layout == pl && v.cached_lines_serial == serial && v.cached_lines_width == width &&
      v.cached_lines_lo_x == lo_x && v.cached_lines_lo_y == lo_y) {
    return;
  }
  v.cached_line_spans.clear();
  PangoLayoutIter* iter = pango_layout_get_iter(pl);
  do {
    PangoRectangle lr{};
    pango_layout_iter_get_line_extents(iter, nullptr, &lr);
    PangoLayoutLine* line = pango_layout_iter_get_line_readonly(iter);
    const int line_start = pango_layout_line_get_start_index(line);
    const int line_end = line_start + pango_layout_line_get_length(line);
    const double base = static_cast<double>(pango_layout_iter_get_baseline(iter)) / PANGO_SCALE;
    const double line_top = static_cast<double>(lo_y) + static_cast<double>(lr.y) / PANGO_SCALE;
    const double line_h = static_cast<double>(lr.height) / PANGO_SCALE;
    const float top_rel = static_cast<float>(static_cast<double>(lr.y) / PANGO_SCALE - base);
    for (uint32_t ri = 0u; ri < static_cast<uint32_t>(v.text_lines.size()); ++ri) {
      const GtkTextLines& t = v.text_lines[ri];
      const int from = std::max(t.start, line_start), to = std::min(t.end, line_end);
      if (to <= from) continue;
      int* ranges = nullptr;
      int count = 0;
      ++g_pango_range_calls;
      pango_layout_line_get_x_ranges(line, from, to, &ranges, &count);
      for (int i = 0; i < count; ++i) {
        const double x0 = static_cast<double>(lo_x) + static_cast<double>(ranges[2 * i]) / PANGO_SCALE;
        const double x1 = static_cast<double>(lo_x) + static_cast<double>(ranges[2 * i + 1]) / PANGO_SCALE;
        if (x1 > x0) v.cached_line_spans.push_back(GtkCachedLineSpan{ri, x0, x1, line_top, line_h, static_cast<double>(lo_y) + base, top_rel});
      }
      g_free(ranges);
    }
  } while (pango_layout_iter_next_line(iter));
  pango_layout_iter_free(iter);
  v.cached_lines_layout = pl;
  v.cached_lines_serial = serial;
  v.cached_lines_width = width;
  v.cached_lines_lo_x = lo_x;
  v.cached_lines_lo_y = lo_y;
}

void paint_label_lines(GtkSnapshot* snapshot, GtkWidget* child, const GtkNodeView& v, const graphene_rect_t& bounds,
                       bool behind_pass) {
  PangoLayout* pl = GTK_IS_LABEL(child) ? gtk_label_get_layout(GTK_LABEL(child)) : nullptr;
  if (pl == nullptr) return;
  const uint8_t mask = behind_pass ? host::kLinesBehindText : uint8_t{NV_TEXT_DECORATION_LINE_THROUGH};
  float reach = 0.0f;
  bool any = false;
  for (const GtkTextLines& t : v.text_lines) {
    const bool has_bg = behind_pass && (t.bg_rgba >> 24u) != 0u;
    const bool has_line = (t.lines.lines & mask) != 0u && (t.lines.rgba >> 24u) != 0u;
    if (!has_bg && !has_line) continue;
    any = true;
    if (has_line) reach = std::max(reach, t.lines.reach());
  }
  if (!any) return;
  int lo_x = 0, lo_y = 0;
  gtk_label_get_layout_offsets(GTK_LABEL(child), &lo_x, &lo_y);
  ensure_cached_line_spans(v, pl, lo_x, lo_y);
  if (v.cached_line_spans.empty()) return;
  graphene_rect_t area = bounds;
  graphene_rect_inset(&area, 0.0f, -reach);
  cairo_t* cr = gtk_snapshot_append_cairo(snapshot, &area);
  const float pixel = 1.0f / static_cast<float>(std::max(1, gtk_widget_get_scale_factor(child)));
  const double ox = bounds.origin.x, oy = bounds.origin.y;
  // Paint inline run backgrounds strictly before behind-glyph lines so paint order is
  // background -> underline/overline -> glyphs -> line-through.
  if (behind_pass) {
    for (const GtkCachedLineSpan& sp : v.cached_line_spans) {
      const GtkTextLines& t = v.text_lines[sp.run_index];
      if ((t.bg_rgba >> 24u) == 0u || !(sp.line_h > 0.0)) continue;
      gtk_internal::set_cairo_rgba(cr, t.bg_rgba);
      cairo_rectangle(cr, ox + sp.x0, oy + sp.line_top, sp.x1 - sp.x0, sp.line_h);
      cairo_fill(cr);
    }
  }
  for (const GtkCachedLineSpan& sp : v.cached_line_spans) {
    const GtkTextLines& t = v.text_lines[sp.run_index];
    host::TextLines sub = t.lines;
    sub.lines &= mask;
    if (sub.lines == 0u || (sub.rgba >> 24u) == 0u) continue;
    gtk_internal::set_cairo_rgba(cr, sub.rgba);
    const double x0 = ox + sp.x0, x1 = ox + sp.x1;
    host::for_each_text_rule(sub, sp.top_rel, pixel, [&](float down, const host::TextLineStroke& s) {
      const double y = oy + sp.baseline - t.shift + down, thick = s.thickness;
      if (sub.style == NV_TEXT_DECORATION_STYLE_SOLID || sub.style == NV_TEXT_DECORATION_STYLE_DOUBLE) {
        const double row = std::round((y - thick * 0.5) / pixel) * pixel;
        cairo_rectangle(cr, x0, row, x1 - x0, std::max(1.0, std::round(thick / pixel)) * pixel);
        cairo_fill(cr);
        return;
      }
      cairo_set_line_width(cr, thick);
      cairo_move_to(cr, x0, y);
      if (sub.style == NV_TEXT_DECORATION_STYLE_WAVY) {
        cairo_set_dash(cr, nullptr, 0, 0.0);
        double sign = 1.0;
        for (double x = x0; x < x1; sign = -sign) {
          // The quadratic wave of the other hosts as a cubic one.
          const double next = std::min(x + s.wave_half, x1), third = (next - x) / 3.0, peak = y + sign * s.wave_amplitude * 2.0 / 3.0;
          cairo_curve_to(cr, x + third, peak, next - third, peak, next, y);
          x = next;
        }
      } else {
        const bool dot = sub.style == NV_TEXT_DECORATION_STYLE_DOTTED;
        const double dash[2] = {dot ? thick : thick * 4.0, dot ? thick * 1.6 : thick * 2.0};
        cairo_set_dash(cr, dash, 2, 0.0);
        cairo_line_to(cr, x1, y);
      }
      cairo_stroke(cr);
    });
  }
  cairo_destroy(cr);
}

#if !NV_GTK_CHECK_VERSION(4, 10, 0)
void add_cairo_stops(cairo_pattern_t* pat, const std::vector<host::BackgroundFill::GradientStop>& stops) {
  for (const auto& s : stops) {
    const GdkRGBA c = gtk_internal::gdk_rgba(s.color);
    cairo_pattern_add_color_stop_rgba(pat, std::clamp(static_cast<double>(s.offset), 0.0, 1.0), c.red, c.green, c.blue, c.alpha);
  }
}
#endif

}  // namespace

namespace gtk_internal {

uint64_t text_lines_pango_range_calls() noexcept { return g_pango_range_calls; }
void reset_text_lines_pango_range_calls() noexcept { g_pango_range_calls = 0u; }

#if NV_GTK_CHECK_VERSION(4, 14, 0)
GskPath* build_box_shape_gsk_path(std::span<const uint8_t> bytes, float ox, float oy, float fw, float fh, float inset_px) {
  GskPathBuilder* pb = gsk_path_builder_new();
  (void)host::resolve_box_shape(bytes, ox, oy, fw, fh, inset_px, [&](uint8_t verb, const float* c) {
    if (verb == NV_PATH_VERB_MOVE_TO) gsk_path_builder_move_to(pb, c[0], c[1]);
    else if (verb == NV_PATH_VERB_LINE_TO) gsk_path_builder_line_to(pb, c[0], c[1]);
    else if (verb == NV_PATH_VERB_CUBIC_TO) gsk_path_builder_cubic_to(pb, c[0], c[1], c[2], c[3], c[4], c[5]);
    else if (verb == NV_PATH_VERB_CLOSE) gsk_path_builder_close(pb);
  });
  return gsk_path_builder_free_to_path(pb);
}

GskPath* build_squircle_gsk_path(float ox, float oy, float fw, float fh, float radius) {
  GskPathBuilder* pb = gsk_path_builder_new();
  host::emit_continuous_rrect(ox, oy, fw, fh, radius,
      [&](float x, float y) { gsk_path_builder_move_to(pb, x, y); },
      [&](float x, float y) { gsk_path_builder_line_to(pb, x, y); },
      [&](float a, float b, float c, float d, float x, float y) { gsk_path_builder_cubic_to(pb, a, b, c, d, x, y); },
      [&]() { gsk_path_builder_close(pb); });
  return gsk_path_builder_free_to_path(pb);
}
#endif

void paint_box_shape_background(GtkSnapshot* snapshot, const GtkNodeView& v, const graphene_rect_t& bounds) {
  const auto& bg_fill = v.background_fill;
  if (!bg_fill.has_value() && (v.background_rgba >> 24u) == 0u) return;
#if NV_GTK_CHECK_VERSION(4, 10, 0)
  int mask_pushed = 0;
  push_box_shape_clip_mask(snapshot, v.border_shape_bytes, bounds, 0.0f, mask_pushed);
  append_background_fill(snapshot, bounds, bg_fill, v.background_rgba);
  while (mask_pushed-- > 0) gtk_snapshot_pop(snapshot);
#else
  cairo_t* cr = gtk_snapshot_append_cairo(snapshot, &bounds);
  cairo_save(cr);
  cairo_set_fill_rule(cr, host::box_shape_is_nonzero(v.border_shape_bytes) ? CAIRO_FILL_RULE_WINDING : CAIRO_FILL_RULE_EVEN_ODD);
  if (append_box_shape_cairo(cr, v.border_shape_bytes, bounds, 0.0f)) {
    bool painted = false;
    if (bg_fill.has_value()) {
      const auto& bf = *bg_fill;
      if (bf.kind == host::BackgroundFill::Kind::Solid && (bf.solid_rgba >> 24u) != 0u) { set_cairo_rgba(cr, bf.solid_rgba); painted = true; }
      else if (bf.kind == host::BackgroundFill::Kind::WideSolid && bf.wide_solid.is_visible()) {
        const auto c = host::wide_color_to_srgb_gamut_mapped(bf.wide_solid);
        cairo_set_source_rgba(cr, c[0], c[1], c[2], c[3]); painted = true;
      } else if (bf.kind == host::BackgroundFill::Kind::Linear && bf.stops.size() >= 2u) {
        const auto gl = host::gradient_line_endpoints(bounds.origin.x, bounds.origin.y, bounds.size.width, bounds.size.height, bf.angle_deg);
        cairo_pattern_t* pat = cairo_pattern_create_linear(gl[0], gl[1], gl[2], gl[3]);
        add_cairo_stops(pat, bf.stops); cairo_set_source(cr, pat); cairo_fill(cr); cairo_pattern_destroy(pat);
      } else if (bf.kind == host::BackgroundFill::Kind::Radial && bf.stops.size() >= 2u) {
        const double cx = bounds.origin.x + (std::isfinite(bf.center_x) ? bf.center_x : 0.5) * bounds.size.width;
        const double cy = bounds.origin.y + (std::isfinite(bf.center_y) ? bf.center_y : 0.5) * bounds.size.height;
        const double sc = std::isfinite(bf.radius) ? std::max<double>(0.0, bf.radius) : 1.0;
        const double rx = sc * bounds.size.width * 0.5, ry = sc * bounds.size.height * 0.5;
        if (rx <= 1e-6 || ry <= 1e-6) { if ((bf.stops.back().color >> 24u) != 0u) { set_cairo_rgba(cr, bf.stops.back().color); painted = true; } }
        else {
          cairo_pattern_t* pat = cairo_pattern_create_radial(0.0, 0.0, 0.0, 0.0, 0.0, 1.0);
          cairo_matrix_t m; cairo_matrix_init(&m, 1.0 / rx, 0.0, 0.0, 1.0 / ry, -cx / rx, -cy / ry);
          cairo_pattern_set_matrix(pat, &m); add_cairo_stops(pat, bf.stops);
          cairo_set_source(cr, pat); cairo_fill(cr); cairo_pattern_destroy(pat);
        }
      } else if (bf.kind == host::BackgroundFill::Kind::Conic && !bf.stops.empty()) { set_cairo_rgba(cr, bf.stops.front().color); painted = true; }
    } else if ((v.background_rgba >> 24u) != 0u) { set_cairo_rgba(cr, v.background_rgba); painted = true; }
    if (painted) cairo_fill(cr);
  }
  cairo_restore(cr); cairo_destroy(cr);
#endif
}

void push_box_shape_clip_mask(GtkSnapshot* snapshot, std::span<const uint8_t> bytes, const graphene_rect_t& box, float inset_px, int& pushed) {
#if NV_GTK_CHECK_VERSION(4, 14, 0)
  const GskFillRule rule = host::box_shape_is_nonzero(bytes) ? GSK_FILL_RULE_WINDING : GSK_FILL_RULE_EVEN_ODD;
  push_gsk_path_mask(snapshot, build_box_shape_gsk_path(bytes, box.origin.x, box.origin.y, box.size.width, box.size.height, inset_px), rule, pushed);
#elif NV_GTK_CHECK_VERSION(4, 10, 0)
  gtk_snapshot_push_mask(snapshot, GSK_MASK_MODE_ALPHA);
  cairo_t* cr = gtk_snapshot_append_cairo(snapshot, &box);
  cairo_set_fill_rule(cr, host::box_shape_is_nonzero(bytes) ? CAIRO_FILL_RULE_WINDING : CAIRO_FILL_RULE_EVEN_ODD);
  if (append_box_shape_cairo(cr, bytes, box, inset_px)) { cairo_set_source_rgba(cr, 0.0, 0.0, 0.0, 1.0); cairo_fill(cr); }
  cairo_destroy(cr); gtk_snapshot_pop(snapshot); ++pushed;
#else
  (void)snapshot; (void)bytes; (void)box; (void)inset_px; (void)pushed;
#endif
}

void push_squircle_clip_mask(GtkSnapshot* snapshot, const graphene_rect_t& box, float radius, int& pushed) {
#if NV_GTK_CHECK_VERSION(4, 14, 0)
  push_gsk_path_mask(snapshot, build_squircle_gsk_path(box.origin.x, box.origin.y, box.size.width, box.size.height, radius), GSK_FILL_RULE_WINDING, pushed);
#else
  GskRoundedRect rr{};
  gsk_rounded_rect_init_from_rect(&rr, &box, std::min(radius, 0.5f * std::min(box.size.width, box.size.height)));
  gtk_snapshot_push_rounded_clip(snapshot, &rr); ++pushed;
#endif
}

GtkWidget* new_fade_bin(GtkNodeView* view) {
  GtkWidget* bin = GTK_WIDGET(g_object_new(nv_gtk_fade_bin_get_type(), nullptr));
  reinterpret_cast<NvGtkFadeBin*>(bin)->view = view;
  return bin;
}
void detach_fade_bin(GtkWidget* bin) noexcept { if (bin != nullptr) reinterpret_cast<NvGtkFadeBin*>(bin)->view = nullptr; }
GtkWidget* new_mask_fixed() { return GTK_WIDGET(g_object_new(nv_gtk_mask_fixed_get_type(), nullptr)); }

void snapshot_masked_child_unfiltered(GtkWidget* parent, GtkWidget* child, GtkSnapshot* snapshot) {
  const auto* v = static_cast<const GtkNodeView*>(g_object_get_data(G_OBJECT(child), kViewKey));
  // The own text of a container with inline widgets is a label without a node of its own.
  if (const auto* owner = v == nullptr ? static_cast<const GtkNodeView*>(g_object_get_data(G_OBJECT(child), kOwnLabelKey)) : nullptr;
      owner != nullptr && !owner->text_lines.empty()) {
    graphene_rect_t box{};
    const bool have_box = gtk_widget_compute_bounds(child, parent, &box);
    if (have_box) paint_label_lines(snapshot, child, *owner, box, true);
    gtk_widget_snapshot_child(parent, child, snapshot);
    if (have_box) paint_label_lines(snapshot, child, *owner, box, false);
    return;
  }
  const bool has_clip_path = v != nullptr && host::box_shape_active(v->clip_path_bytes);
  const bool has_box_shape = v != nullptr && host::box_shape_active(v->border_shape_bytes);
  const bool has_squircle =
#if NV_GTK_CHECK_VERSION(4, 14, 0)
      !has_box_shape && v != nullptr && v->corner_curve == NV_CORNER_CURVE_CONTINUOUS && v->border_radius > 0.0f;
#else
      false;
#endif
  const bool has_stripe = !has_box_shape && !has_squircle && v != nullptr && v->resolved_borders.has_visible_stripe();
  const bool has_custom_borders =
      !has_box_shape && !has_squircle && v != nullptr && v->resolved_borders.has_visible_border() &&
      (v->resolved_borders.has_dash || (v->border_radius > 0.0f && v->resolved_borders.has_any_flat_clipped_side()) ||
       has_stripe);
  const bool has_conic = !has_box_shape && !has_squircle && v != nullptr && v->background_fill.has_value() &&
                         v->background_fill->kind == host::BackgroundFill::Kind::Conic && v->background_fill->stops.size() >= 2u;
  const bool has_lines = v != nullptr && v->kind == WidgetKind::Label && !v->text_lines.empty();
  if (!has_clip_path && !has_box_shape && !has_squircle && !has_custom_borders && !has_stripe && !has_conic && !has_lines) {
    gtk_widget_snapshot_child(parent, child, snapshot); return;
  }
  graphene_rect_t bounds{};
  if (!gtk_widget_compute_bounds(child, parent, &bounds) || !(bounds.size.width > 0.0f) || !(bounds.size.height > 0.0f)) {
    if (!has_clip_path) gtk_widget_snapshot_child(parent, child, snapshot);
    return;
  }
  const float fw = bounds.size.width, fh = bounds.size.height;
  int pushed = 0;
  if (has_clip_path) push_box_shape_clip_mask(snapshot, v->clip_path_bytes, bounds, 0.0f, pushed);
#if NV_GTK_CHECK_VERSION(4, 14, 0)
  const float ox = bounds.origin.x, oy = bounds.origin.y;
#endif
  const bool defer_backdrop = v->content != nullptr && v->content == v->widget && gtk_widget_has_css_class(v->content, "nv-blend-host") != FALSE;
  if (has_box_shape) {
    const float bw = std::min(v->resolved_borders.uniform_width(), std::min(fw, fh) * 0.5f);
    paint_box_shape_shadows(snapshot, *v, bounds, bw, false);
    if (!defer_backdrop) {
      paint_box_shape_background(snapshot, *v, bounds);
      if (v->resolved_borders.has_visible_stripe()) paint_edge_stripe(snapshot, *v, bounds);
      paint_box_shape_shadows(snapshot, *v, bounds, bw, true);
    }
    int child_clip = 0;
    if (v->clips_overflow) push_box_shape_clip_mask(snapshot, v->border_shape_bytes, bounds, bw, child_clip);
    if (has_lines) paint_label_lines(snapshot, child, *v, bounds, true);
    gtk_widget_snapshot_child(parent, child, snapshot);
    if (has_lines) paint_label_lines(snapshot, child, *v, bounds, false);
    while (child_clip-- > 0) gtk_snapshot_pop(snapshot);
    paint_box_shape_borders_and_rings(snapshot, *v, bounds);
    while (pushed-- > 0) gtk_snapshot_pop(snapshot);
    return;
  }
#if NV_GTK_CHECK_VERSION(4, 14, 0)
  if (has_squircle) {
    const float squircle_bw = std::min(v->resolved_borders.uniform_width(), std::min(fw, fh) * 0.5f);
    if (!v->box_shadows.empty()) paint_box_shape_shadows(snapshot, *v, bounds, squircle_bw, false);
    int squircle_pushed = 0;
    push_gsk_path_mask(snapshot, build_squircle_gsk_path(ox, oy, fw, fh, v->border_radius), GSK_FILL_RULE_WINDING, squircle_pushed);
    if (!defer_backdrop) {
      append_background_fill(snapshot, bounds, v->background_fill, v->background_rgba);
      if (v->resolved_borders.has_visible_stripe()) paint_edge_stripe(snapshot, *v, bounds);
      if (!v->box_shadows.empty()) paint_box_shape_shadows(snapshot, *v, bounds, squircle_bw, true);
    }
    if (has_lines) paint_label_lines(snapshot, child, *v, bounds, true);
    gtk_widget_snapshot_child(parent, child, snapshot);
    if (has_lines) paint_label_lines(snapshot, child, *v, bounds, false);
    paint_squircle_borders(snapshot, *v, bounds);
    while (squircle_pushed-- > 0) gtk_snapshot_pop(snapshot);
    if (v->resolved_borders.has_visible_ring()) paint_squircle_ring(snapshot, *v, bounds);
    paint_squircle_outline(snapshot, *v, bounds);
    while (pushed-- > 0) gtk_snapshot_pop(snapshot);
    return;
  }
#endif
  const bool has_behind_lines = has_lines && std::any_of(v->text_lines.begin(), v->text_lines.end(), [](const GtkTextLines& t) {
    return (t.lines.lines & host::kLinesBehindText) != 0u && (t.lines.rgba >> 24u) != 0u;
  });
  const bool paint_label_bg = has_behind_lines && !has_conic && !has_stripe && !defer_backdrop &&
                              (v->background_fill.has_value() || (v->background_rgba >> 24u) != 0u);
  if (((has_conic || has_stripe) && !defer_backdrop) || paint_label_bg) {
    const bool round = v->border_radius > 0.0f;
    if (round) { GskRoundedRect rr{}; gsk_rounded_rect_init_from_rect(&rr, &bounds, std::min(v->border_radius, std::min(fw, fh) * 0.5f)); gtk_snapshot_push_rounded_clip(snapshot, &rr); }
    append_background_fill(snapshot, bounds, v->background_fill, (has_stripe || paint_label_bg) ? v->background_rgba : 0u);
    if (round) gtk_snapshot_pop(snapshot);
    if (has_stripe) paint_edge_stripe(snapshot, *v, bounds);
  }
  if (has_lines) paint_label_lines(snapshot, child, *v, bounds, true);
  gtk_widget_snapshot_child(parent, child, snapshot);
  if (has_lines) paint_label_lines(snapshot, child, *v, bounds, false);
  if (has_custom_borders) paint_rrect_borders(snapshot, *v, bounds);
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
    const bool has_cutout = host::is_cutout_mask(cv->mask_image_bytes);
    if (!has_clip && !has_shape && !has_cutout) continue;
    graphene_point_t local = pt;
    if (cur != widget && !gtk_widget_compute_point(widget, cur, &pt, &local)) return false;
    const float w = static_cast<float>(gtk_widget_get_width(cur)), h = static_cast<float>(gtk_widget_get_height(cur));
    if (has_clip && !host::box_shape_contains_point(cv->clip_path_bytes, local.x, local.y, w, h)) return false;
    if (has_shape && (cur == widget || cv->clips_overflow) && !host::box_shape_contains_point(cv->border_shape_bytes, local.x, local.y, w, h)) return false;
    if (has_cutout && !host::cutout_mask_contains_point(cv->mask_image_bytes, local.x, local.y, w, h)) return false;
  }
  return true;
}

static int push_filter_stages(GtkSnapshot* snapshot, const host::FilterStages& stages) {
  int pushed = 0;
  for (uint32_t i = stages.count; i-- > 0;) {
    const host::FilterStage& s = stages.items[i];
    if (s.kind == NV_FILTER_STAGE_BLUR) {
      gtk_snapshot_push_blur(snapshot, 2.0 * static_cast<double>(s.f[0]));
    } else if (s.kind == NV_FILTER_STAGE_MATRIX) {
      float t[16];
      for (int r = 0; r < 4; ++r) for (int c = 0; c < 4; ++c) t[c * 4 + r] = s.f[r * 5 + c];
      graphene_matrix_t m; graphene_matrix_init_from_float(&m, t);
      graphene_vec4_t off; graphene_vec4_init(&off, s.f[4], s.f[9], s.f[14], s.f[19]);
      gtk_snapshot_push_color_matrix(snapshot, &m, &off);
    } else if (s.kind == NV_FILTER_STAGE_DROP_SHADOW) {
      const GskShadow shadow{gdk_rgba(s.color), s.f[0], s.f[1], 2.0f * s.f[2]};
      gtk_snapshot_push_shadow(snapshot, &shadow, 1);
    } else continue;
    ++pushed;
  }
  return pushed;
}

void snapshot_masked_child(GtkWidget* parent, GtkWidget* child, GtkSnapshot* snapshot) {
  const auto* v = static_cast<const GtkNodeView*>(g_object_get_data(G_OBJECT(child), kViewKey));
  int pushed = 0;
  graphene_rect_t bounds{};
  const bool have_bounds = v != nullptr && gtk_widget_compute_bounds(child, parent, &bounds);
  if (v != nullptr && !v->mask_image_bytes.empty() && have_bounds) {
    pushed += push_mask_image(snapshot, v->mask_image_bytes, bounds);
  }
  if (v != nullptr && !v->filter.empty() && filter_stages_need_cpu(v->filter) && have_bounds &&
      bounds.size.width > 0.0f && bounds.size.height > 0.0f) {
    GtkSnapshot* sub = gtk_snapshot_new();
    snapshot_masked_child_unfiltered(parent, child, sub);
    if (GskRenderNode* node = gtk_snapshot_free_to_node(sub)) {
      const double scale = static_cast<double>(std::max(1, gtk_widget_get_scale_factor(child)));
      append_filtered_render_node_cpu(snapshot, node, bounds, v->filter, false, scale);
      gsk_render_node_unref(node);
    }
  } else {
    if (v != nullptr && !v->filter.empty()) pushed += push_filter_stages(snapshot, v->filter);
    snapshot_masked_child_unfiltered(parent, child, snapshot);
  }
  while (pushed-- > 0) gtk_snapshot_pop(snapshot);
}

}  // namespace gtk_internal

}  // namespace nv::gtk
