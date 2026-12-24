// GTK4 Cairo/GSK border, per-side `BoxBorders`, and squircle/`border_shape` focus-ring painters.
#include <nv/gtk/internal.hpp>

#include <nv/host/box_shape.hpp>

#include <algorithm>
#include <cmath>

namespace nv::gtk::gtk_internal {

namespace {

void set_cairo_rgba(cairo_t* cr, uint32_t rgba) noexcept {
  cairo_set_source_rgba(cr, static_cast<double>((rgba >> 0u) & 0xFFu) / 255.0,
                        static_cast<double>((rgba >> 8u) & 0xFFu) / 255.0,
                        static_cast<double>((rgba >> 16u) & 0xFFu) / 255.0,
                        static_cast<double>((rgba >> 24u) & 0xFFu) / 255.0);
}

bool append_box_shape_cairo(cairo_t* cr, std::span<const uint8_t> bytes, const graphene_rect_t& box,
                            float inset_px) {
  uint32_t verbs = 0u;
  const bool ok = host::resolve_box_shape(
      bytes, box.origin.x, box.origin.y, box.size.width, box.size.height, inset_px,
      [&](uint8_t verb, const float* c) {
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

void apply_cairo_dash(cairo_t* cr, uint8_t style, float dash_width) {
  if (style == NV_BORDER_STYLE_DASHED || style == NV_BORDER_STYLE_DOTTED) {
    const auto pat = host::border_dash_pattern(style, dash_width);
    const double d[2] = {pat[0], pat[1]};
    cairo_set_dash(cr, d, 2, 0.0);
    cairo_set_line_cap(cr, style == NV_BORDER_STYLE_DOTTED ? CAIRO_LINE_CAP_ROUND : CAIRO_LINE_CAP_BUTT);
  } else {
    cairo_set_dash(cr, nullptr, 0, 0.0);
    cairo_set_line_cap(cr, CAIRO_LINE_CAP_BUTT);
  }
}

void draw_per_side_cairo(cairo_t* cr, const graphene_rect_t& box, const host::ResolvedBoxBorders& rb) {
  const double x0 = box.origin.x, y0 = box.origin.y;
  const double x1 = x0 + box.size.width, y1 = y0 + box.size.height;
  const float half_min = 0.5f * std::min(box.size.width, box.size.height);
  const float ws[4] = {
      rb.sides[0].visible() ? std::min(rb.sides[0].width, half_min) : 0.0f,
      rb.sides[1].visible() ? std::min(rb.sides[1].width, half_min) : 0.0f,
      rb.sides[2].visible() ? std::min(rb.sides[2].width, half_min) : 0.0f,
      rb.sides[3].visible() ? std::min(rb.sides[3].width, half_min) : 0.0f,
  };
  const double ix0 = x0 + ws[3], iy0 = y0 + ws[0], ix1 = x1 - ws[1], iy1 = y1 - ws[2];
  const double quads[4][4][2] = {
      {{x0, y0}, {x1, y0}, {ix1, iy0}, {ix0, iy0}},
      {{x1, y0}, {x1, y1}, {ix1, iy1}, {ix1, iy0}},
      {{x0, y1}, {x1, y1}, {ix1, iy1}, {ix0, iy1}},
      {{x0, y0}, {ix0, iy0}, {ix0, iy1}, {x0, y1}},
  };
  for (int i = 0; i < 4; ++i) {
    const auto& s = rb.sides[static_cast<size_t>(i)];
    const float w = ws[i];
    if (!s.visible() || !(w > 0.0f)) continue;
    set_cairo_rgba(cr, s.color);
    if (s.style == NV_BORDER_STYLE_SOLID ||
        (s.style == NV_BORDER_STYLE_DOUBLE && w < host::kBorderDoubleMinWidth)) {
      cairo_new_path(cr);
      cairo_move_to(cr, quads[i][0][0], quads[i][0][1]);
      for (int k = 1; k < 4; ++k) cairo_line_to(cr, quads[i][k][0], quads[i][k][1]);
      cairo_close_path(cr);
      cairo_fill(cr);
    } else if (s.style == NV_BORDER_STYLE_DOUBLE) {
      const double band = static_cast<double>(w) / 3.0;
      cairo_set_dash(cr, nullptr, 0, 0.0);
      cairo_set_line_cap(cr, CAIRO_LINE_CAP_BUTT);
      cairo_set_line_width(cr, band);
      for (const double o : {band * 0.5, static_cast<double>(w) - band * 0.5}) {
        if (i == 0) { cairo_move_to(cr, x0, y0 + o); cairo_line_to(cr, x1, y0 + o); }
        else if (i == 1) { cairo_move_to(cr, x1 - o, y0); cairo_line_to(cr, x1 - o, y1); }
        else if (i == 2) { cairo_move_to(cr, x0, y1 - o); cairo_line_to(cr, x1, y1 - o); }
        else { cairo_move_to(cr, x0 + o, y0); cairo_line_to(cr, x0 + o, y1); }
        cairo_stroke(cr);
      }
    } else {
      const double half = 0.5 * static_cast<double>(w);
      cairo_set_line_width(cr, static_cast<double>(w));
      apply_cairo_dash(cr, s.style, w);
      if (i == 0) { cairo_move_to(cr, x0, y0 + half); cairo_line_to(cr, x1, y0 + half); }
      else if (i == 1) { cairo_move_to(cr, x1 - half, y0); cairo_line_to(cr, x1 - half, y1); }
      else if (i == 2) { cairo_move_to(cr, x0, y1 - half); cairo_line_to(cr, x1, y1 - half); }
      else { cairo_move_to(cr, x0 + half, y0); cairo_line_to(cr, x0 + half, y1); }
      cairo_stroke(cr);
    }
  }
}

void paint_box_shape_band(GtkSnapshot* snapshot, std::span<const uint8_t> bytes, const graphene_rect_t& box,
                          const graphene_rect_t& clip_bounds, float inset_px, float stroke_width, uint32_t rgba,
                          uint8_t style = NV_BORDER_STYLE_SOLID) {
  if (!(stroke_width > 0.0f) || (rgba >> 24u) == 0u || style == NV_BORDER_STYLE_NONE) return;
  if (style == NV_BORDER_STYLE_DOUBLE && stroke_width >= host::kBorderDoubleMinWidth) {
    const float band = stroke_width / 3.0f;
    paint_box_shape_band(snapshot, bytes, box, clip_bounds, inset_px, band, rgba, NV_BORDER_STYLE_SOLID);
    paint_box_shape_band(snapshot, bytes, box, clip_bounds, inset_px + stroke_width - band, band, rgba,
                         NV_BORDER_STYLE_SOLID);
    return;
  }
  cairo_t* cr = gtk_snapshot_append_cairo(snapshot, &clip_bounds);
  cairo_save(cr);
  cairo_set_fill_rule(cr, CAIRO_FILL_RULE_EVEN_ODD);
  set_cairo_rgba(cr, rgba);
  cairo_set_line_join(cr, CAIRO_LINE_JOIN_ROUND);
  if (style == NV_BORDER_STYLE_DASHED || style == NV_BORDER_STYLE_DOTTED) {
    if (append_box_shape_cairo(cr, bytes, box, inset_px + 0.5f * stroke_width)) {
      cairo_set_line_width(cr, static_cast<double>(stroke_width));
      apply_cairo_dash(cr, style, stroke_width);
      cairo_stroke(cr);
      cairo_restore(cr);
      cairo_destroy(cr);
      return;
    }
    cairo_new_path(cr);
  }
  if (append_box_shape_cairo(cr, bytes, box, inset_px)) {
    cairo_clip_preserve(cr);
    cairo_set_line_width(cr, 2.0 * static_cast<double>(stroke_width));
    apply_cairo_dash(cr, style, stroke_width);
    cairo_stroke(cr);
  }
  cairo_restore(cr);
  cairo_destroy(cr);
}

#if GTK_CHECK_VERSION(4, 14, 0)
GskPath* make_squircle_path(float ox, float oy, float fw, float fh, float radius) {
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

void stroke_squircle_band(GtkSnapshot* snapshot, float ox, float oy, float fw, float fh, float radius,
                          float expand, float sw, uint32_t rgba, uint8_t style) {
  const float iw = fw + 2.0f * expand, ih = fh + 2.0f * expand;
  if (!(sw > 0.0f) || !(iw > 0.0f) || !(ih > 0.0f) || (rgba >> 24u) == 0u || style == NV_BORDER_STYLE_NONE) return;
  const float rr = radius > 0.0f ? std::max(0.0f, radius + expand) : 0.0f;
  GskPath* bp = make_squircle_path(ox - expand, oy - expand, iw, ih, rr);
  GskStroke* stroke = gsk_stroke_new(sw);
  if (style == NV_BORDER_STYLE_DASHED || style == NV_BORDER_STYLE_DOTTED) {
    const auto pat = host::border_dash_pattern(style, sw);
    gsk_stroke_set_dash(stroke, pat.data(), 2u);
    if (style == NV_BORDER_STYLE_DOTTED) gsk_stroke_set_line_cap(stroke, GSK_LINE_CAP_ROUND);
  }
  const GdkRGBA col{
      static_cast<float>((rgba >> 0u) & 0xFFu) / 255.0f,
      static_cast<float>((rgba >> 8u) & 0xFFu) / 255.0f,
      static_cast<float>((rgba >> 16u) & 0xFFu) / 255.0f,
      static_cast<float>((rgba >> 24u) & 0xFFu) / 255.0f,
  };
  gtk_snapshot_append_stroke(snapshot, bp, stroke, &col);
  gsk_path_unref(bp);
  gsk_stroke_free(stroke);
}
#endif

}  // namespace

void paint_box_shape_borders_and_rings(GtkSnapshot* snapshot, const GtkNodeView& v, const graphene_rect_t& bounds) {
  const float ox = bounds.origin.x, oy = bounds.origin.y;
  const float fw = bounds.size.width, fh = bounds.size.height;
  const auto& rb = v.resolved_borders;
  if (rb.has_visible_border()) {
    if (rb.is_uniform_border()) {
      const auto& s0 = rb.sides[0];
      const float bw = s0.visible() ? std::min(s0.width, std::min(fw, fh) * 0.5f) : 0.0f;
      if (bw > 0.0f) {
        paint_box_shape_band(snapshot, v.border_shape_bytes, bounds, bounds, 0.0f, bw, s0.color, s0.style);
      }
    } else {
      cairo_t* cr = gtk_snapshot_append_cairo(snapshot, &bounds);
      cairo_save(cr);
      cairo_set_fill_rule(cr, CAIRO_FILL_RULE_EVEN_ODD);
      if (append_box_shape_cairo(cr, v.border_shape_bytes, bounds, 0.0f)) {
        cairo_clip(cr);
        draw_per_side_cairo(cr, bounds, rb);
      }
      cairo_restore(cr);
      cairo_destroy(cr);
    }
  }
  if (rb.has_visible_ring()) {
    const auto& rg = rb.ring;
    const float off = rg.offset_width > 0.0f ? rg.offset_width : 0.0f;
    if (rg.inset) {
      if (off > 0.0f && (rg.offset_color >> 24u) != 0u) {
        paint_box_shape_band(snapshot, v.border_shape_bytes, bounds, bounds, 0.0f, off, rg.offset_color);
      }
      paint_box_shape_band(snapshot, v.border_shape_bytes, bounds, bounds, off, rg.width, rg.color);
    } else {
      const float pad = off + rg.width + 2.0f;
      const graphene_rect_t rbounds = GRAPHENE_RECT_INIT(ox - pad, oy - pad, fw + 2.0f * pad, fh + 2.0f * pad);
      if (off > 0.0f && (rg.offset_color >> 24u) != 0u) {
        paint_box_shape_band(snapshot, v.border_shape_bytes, bounds, rbounds, -off, off, rg.offset_color);
      }
      paint_box_shape_band(snapshot, v.border_shape_bytes, bounds, rbounds, -(off + rg.width), rg.width, rg.color);
    }
  }
  if (v.outline_style != NV_BORDER_STYLE_NONE && v.outline_width > 0.0f && (v.outline_color >> 24u) != 0u) {
    const float ow = v.outline_width;
    const float off = std::isfinite(v.outline_offset) ? v.outline_offset : 0.0f;
    const float pad = std::max(0.0f, off + ow) + ow + 2.0f;
    const graphene_rect_t obounds = GRAPHENE_RECT_INIT(ox - pad, oy - pad, fw + 2.0f * pad, fh + 2.0f * pad);
    paint_box_shape_band(snapshot, v.border_shape_bytes, bounds, obounds, -(off + ow), ow,
                         v.outline_color, v.outline_style);
  }
}

void paint_squircle_borders(GtkSnapshot* snapshot, const GtkNodeView& v, const graphene_rect_t& bounds) {
#if GTK_CHECK_VERSION(4, 14, 0)
  const auto& rb = v.resolved_borders;
  if (!rb.has_visible_border()) return;
  if (!rb.is_uniform_border()) {
    cairo_t* cr = gtk_snapshot_append_cairo(snapshot, &bounds);
    draw_per_side_cairo(cr, bounds, rb);
    cairo_destroy(cr);
    return;
  }
  const auto& s0 = rb.sides[0];
  if (!s0.visible()) return;
  const float ox = bounds.origin.x, oy = bounds.origin.y;
  const float fw = bounds.size.width, fh = bounds.size.height;
  const float bw = std::min(s0.width, std::min(fw, fh) * 0.5f);
  if (s0.style == NV_BORDER_STYLE_DOUBLE && bw >= host::kBorderDoubleMinWidth) {
    const float band = bw / 3.0f;
    stroke_squircle_band(snapshot, ox, oy, fw, fh, v.border_radius, -band * 0.5f, band, s0.color, NV_BORDER_STYLE_SOLID);
    stroke_squircle_band(snapshot, ox, oy, fw, fh, v.border_radius, -(bw - band * 0.5f), band, s0.color,
                         NV_BORDER_STYLE_SOLID);
  } else if (bw > 0.0f) {
    stroke_squircle_band(snapshot, ox, oy, fw, fh, v.border_radius, -bw * 0.5f, bw, s0.color, s0.style);
  }
#else
  (void)snapshot; (void)v; (void)bounds;
#endif
}

void paint_squircle_ring(GtkSnapshot* snapshot, const GtkNodeView& v, const graphene_rect_t& bounds) {
#if GTK_CHECK_VERSION(4, 14, 0)
  if (!v.resolved_borders.has_visible_ring()) return;
  const auto& rg = v.resolved_borders.ring;
  const float ox = bounds.origin.x, oy = bounds.origin.y;
  const float fw = bounds.size.width, fh = bounds.size.height;
  const float off = rg.offset_width > 0.0f ? rg.offset_width : 0.0f;
  const float sign = rg.inset ? -1.0f : 1.0f;
  if (off > 0.0f && (rg.offset_color >> 24u) != 0u) {
    stroke_squircle_band(snapshot, ox, oy, fw, fh, v.border_radius, sign * (off * 0.5f), off, rg.offset_color,
                         NV_BORDER_STYLE_SOLID);
  }
  stroke_squircle_band(snapshot, ox, oy, fw, fh, v.border_radius, sign * (off + rg.width * 0.5f), rg.width, rg.color,
                       NV_BORDER_STYLE_SOLID);
#else
  (void)snapshot; (void)v; (void)bounds;
#endif
}

}  // namespace nv::gtk::gtk_internal
