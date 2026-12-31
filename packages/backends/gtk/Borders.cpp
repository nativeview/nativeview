// GTK4 Cairo/GSK border, per-side `BoxBorders`, and squircle/`border_shape` focus-ring painters.
#include <nv/gtk/internal.hpp>

#include <nv/host/box_shape.hpp>

#include <algorithm>
#include <cmath>
#include <vector>

namespace nv::gtk::gtk_internal {

bool append_box_shape_cairo(cairo_t* cr, std::span<const uint8_t> bytes, const graphene_rect_t& box, float inset_px) {
  uint32_t verbs = 0u;
  const bool ok = host::resolve_box_shape(bytes, box.origin.x, box.origin.y, box.size.width, box.size.height, inset_px,
                                          [&](uint8_t verb, const float* c) {
    ++verbs;
    if (verb == NV_PATH_VERB_MOVE_TO) cairo_move_to(cr, c[0], c[1]);
    else if (verb == NV_PATH_VERB_LINE_TO) cairo_line_to(cr, c[0], c[1]);
    else if (verb == NV_PATH_VERB_CUBIC_TO) cairo_curve_to(cr, c[0], c[1], c[2], c[3], c[4], c[5]);
    else if (verb == NV_PATH_VERB_CLOSE) cairo_close_path(cr);
  });
  return ok && verbs > 0u;
}

bool append_squircle_cairo(cairo_t* cr, float x, float y, float w, float h, float radius) {
  if (!(w > 0.0f) || !(h > 0.0f)) return false;
  host::emit_continuous_rrect(x, y, w, h, std::max(0.0f, radius),
      [&](float px, float py) { cairo_move_to(cr, px, py); },
      [&](float px, float py) { cairo_line_to(cr, px, py); },
      [&](float a, float b, float c, float d, float px, float py) { cairo_curve_to(cr, a, b, c, d, px, py); },
      [&]() { cairo_close_path(cr); });
  return true;
}

namespace {

void apply_cairo_dash(cairo_t* cr, uint8_t style, float sw, float perim = 0.0f,
                      bool has_dash = false, const host::DashPattern& dash = {}) {
  if (const auto r = host::resolve_dash_with_dot_eps(style, sw, perim, has_dash, dash)) {
    const double d[2] = {static_cast<double>(r->on), static_cast<double>(r->off)};
    cairo_set_dash(cr, d, 2, 0.0);
    cairo_set_line_cap(cr, r->cap == NV_STROKE_CAP_ROUND ? CAIRO_LINE_CAP_ROUND
                          : r->cap == NV_STROKE_CAP_SQUARE ? CAIRO_LINE_CAP_SQUARE : CAIRO_LINE_CAP_BUTT);
  } else {
    cairo_set_dash(cr, nullptr, 0, 0.0);
    cairo_set_line_cap(cr, CAIRO_LINE_CAP_BUTT);
  }
}

void append_rrect_cairo(cairo_t* cr, float x, float y, float w, float h, float r) {
  const double rr = std::clamp<double>(r, 0.0, 0.5 * std::min(w, h));
  if (!(rr > 0.0)) { cairo_rectangle(cr, x, y, w, h); return; }
  constexpr double kH = 1.5707963267948966;
  cairo_new_sub_path(cr);
  cairo_arc(cr, x + w - rr, y + rr, rr, -kH, 0.0);
  cairo_arc(cr, x + w - rr, y + h - rr, rr, 0.0, kH);
  cairo_arc(cr, x + rr, y + h - rr, rr, kH, 2.0 * kH);
  cairo_arc(cr, x + rr, y + rr, rr, 2.0 * kH, 3.0 * kH);
  cairo_close_path(cr);
}

void append_elliptical_rrect_cairo(cairo_t* cr, double x, double y, double w, double h, double rx[4], double ry[4]) {
  if (!(w > 0.0) || !(h > 0.0)) return;
  for (int k = 0; k < 4; ++k) if (!(rx[k] > 0.0 && ry[k] > 0.0)) rx[k] = ry[k] = 0.0;
  double s = 1.0;
  auto fit = [&](double span, double a, double b) { if (a + b > span && a + b > 0.0) s = std::min(s, span / (a + b)); };
  fit(w, rx[0], rx[1]); fit(w, rx[3], rx[2]); fit(h, ry[0], ry[3]); fit(h, ry[1], ry[2]);
  if (s < 1.0) for (int k = 0; k < 4; ++k) { rx[k] *= s; ry[k] *= s; }
  constexpr double kO = 1.0 - 0.5522847498307936;
  const double x1 = x + w, y1 = y + h;
  cairo_new_sub_path(cr);
  cairo_move_to(cr, x + rx[0], y); cairo_line_to(cr, x1 - rx[1], y);
  if (rx[1] > 0.0) cairo_curve_to(cr, x1 - rx[1] * kO, y, x1, y + ry[1] * kO, x1, y + ry[1]); else cairo_line_to(cr, x1, y);
  cairo_line_to(cr, x1, y1 - ry[2]);
  if (rx[2] > 0.0) cairo_curve_to(cr, x1, y1 - ry[2] * kO, x1 - rx[2] * kO, y1, x1 - rx[2], y1); else cairo_line_to(cr, x1, y1);
  cairo_line_to(cr, x + rx[3], y1);
  if (rx[3] > 0.0) cairo_curve_to(cr, x + rx[3] * kO, y1, x, y1 - ry[3] * kO, x, y1 - ry[3]); else cairo_line_to(cr, x, y1);
  cairo_line_to(cr, x, y + ry[0]);
  if (rx[0] > 0.0) cairo_curve_to(cr, x, y + ry[0] * kO, x + rx[0] * kO, y, x + rx[0], y); else cairo_line_to(cr, x, y);
  cairo_close_path(cr);
}

bool append_outer_contour_cairo(cairo_t* cr, const GtkNodeView& v, const graphene_rect_t& box, bool use_squircle) {
  if (host::box_shape_active(v.border_shape_bytes)) return append_box_shape_cairo(cr, v.border_shape_bytes, box, 0.0f);
  if (use_squircle && v.border_radius > 0.0f) return append_squircle_cairo(cr, box.origin.x, box.origin.y, box.size.width, box.size.height, v.border_radius);
  append_rrect_cairo(cr, box.origin.x, box.origin.y, box.size.width, box.size.height, v.border_radius);
  return true;
}

bool append_inner_contour_cairo(cairo_t* cr, const GtkNodeView& v, const graphene_rect_t& box,
                                const float w[4], bool use_squircle, float fallback_inset = -1.0f) {
  const float fw = box.size.width, fh = box.size.height, iw = fw - w[3] - w[1], ih = fh - w[0] - w[2];
  if (!(iw > 0.0f) || !(ih > 0.0f)) return false;
  const float ix = box.origin.x + w[3], iy = box.origin.y + w[0];
  const bool uni = w[0] == w[1] && w[1] == w[2] && w[2] == w[3];
  if (host::box_shape_active(v.border_shape_bytes)) {
    if (!host::box_shape_offsets_exactly(v.border_shape_bytes)) return append_box_shape_cairo(cr, v.border_shape_bytes, box, 0.0f);
    if (uni) return append_box_shape_cairo(cr, v.border_shape_bytes, box, w[0]);
    float cr4[4] = {}; bool cont = false;
    if (host::box_shape_rect_radii(v.border_shape_bytes, fw, fh, cr4, cont)) {
      double rx[4] = {std::max(0.0, double(cr4[0]) - w[3]), std::max(0.0, double(cr4[1]) - w[1]),
                      std::max(0.0, double(cr4[2]) - w[1]), std::max(0.0, double(cr4[3]) - w[3])};
      double ry[4] = {std::max(0.0, double(cr4[0]) - w[0]), std::max(0.0, double(cr4[1]) - w[0]),
                      std::max(0.0, double(cr4[2]) - w[2]), std::max(0.0, double(cr4[3]) - w[2])};
      append_elliptical_rrect_cairo(cr, ix, iy, iw, ih, rx, ry);
      return true;
    }
    const float ins = fallback_inset >= 0.0f ? fallback_inset : std::max({w[0], w[1], w[2], w[3]});
    return append_box_shape_cairo(cr, v.border_shape_bytes, box, ins);
  }
  const float br = std::clamp(std::isfinite(v.border_radius) ? v.border_radius : 0.0f, 0.0f, 0.5f * std::min(fw, fh));
  if (!(br > 0.0f)) { cairo_rectangle(cr, ix, iy, iw, ih); return true; }
  if (uni) {
    const float ir = std::max(0.0f, br - w[0]);
    if (use_squircle && ir > 0.0f) return append_squircle_cairo(cr, ix, iy, iw, ih, ir);
    append_rrect_cairo(cr, ix, iy, iw, ih, ir);
    return true;
  }
  double rx[4] = {std::max(0.0, double(br) - w[3]), std::max(0.0, double(br) - w[1]),
                  std::max(0.0, double(br) - w[1]), std::max(0.0, double(br) - w[3])};
  double ry[4] = {std::max(0.0, double(br) - w[0]), std::max(0.0, double(br) - w[0]),
                  std::max(0.0, double(br) - w[2]), std::max(0.0, double(br) - w[2])};
  append_elliptical_rrect_cairo(cr, ix, iy, iw, ih, rx, ry);
  return true;
}

void append_side_wedge_cairo(cairo_t* cr, const graphene_rect_t& box, const float w[4], double cext, size_t side) {
  const double x0 = box.origin.x, y0 = box.origin.y, rw = box.size.width, rh = box.size.height, x1 = x0 + rw, y1 = y0 + rh;
  const double sx = (w[3] + w[1] > rw && w[3] + w[1] > 0.0) ? rw / (w[3] + w[1]) : 1.0;
  const double sy = (w[0] + w[2] > rh && w[0] + w[2] > 0.0) ? rh / (w[0] + w[2]) : 1.0;
  auto cp = [&](double wx, double wy) -> std::pair<double, double> {
    const double dx = wx * sx, dy = wy * sy;
    if (!(cext > 0.0)) return {dx, dy};
    if (dx == 0.0 && dy == 0.0) return {0.0, 0.0};
    if (dx == 0.0) return {0.0, std::min(std::max(dy, cext), rh)};
    if (dy == 0.0) return {std::min(std::max(dx, cext), rw), 0.0};
    const double sc = std::max(cext / std::max(dx, dy), 1.0);
    return {std::min(dx * sc, rw * 0.5), std::min(dy * sc, rh * 0.5)};
  };
  const auto [tlx, tly] = cp(w[3], w[0]); const auto [trx, try_] = cp(w[1], w[0]);
  const auto [brx, bry] = cp(w[1], w[2]); const auto [blx, bly] = cp(w[3], w[2]);
  double p[4][2];
  if (side == 0u) { p[0][0]=x0; p[0][1]=y0; p[1][0]=x1; p[1][1]=y0; p[2][0]=x1-trx; p[2][1]=y0+try_; p[3][0]=x0+tlx; p[3][1]=y0+tly; }
  else if (side == 1u) { p[0][0]=x1; p[0][1]=y0; p[1][0]=x1; p[1][1]=y1; p[2][0]=x1-brx; p[2][1]=y1-bry; p[3][0]=x1-trx; p[3][1]=y0+try_; }
  else if (side == 2u) { p[0][0]=x1; p[0][1]=y1; p[1][0]=x0; p[1][1]=y1; p[2][0]=x0+blx; p[2][1]=y1-bly; p[3][0]=x1-brx; p[3][1]=y1-bry; }
  else { p[0][0]=x0; p[0][1]=y1; p[1][0]=x0; p[1][1]=y0; p[2][0]=x0+tlx; p[2][1]=y0+tly; p[3][0]=x0+blx; p[3][1]=y1-bly; }
  cairo_move_to(cr, p[0][0], p[0][1]);
  for (int k = 1; k < 4; ++k) cairo_line_to(cr, p[k][0], p[k][1]);
  cairo_close_path(cr);
}

void draw_per_side_cairo(cairo_t* cr, const GtkNodeView& v, const graphene_rect_t& box, bool use_squircle) {
  const auto& rb = v.resolved_borders;
  const float fw = box.size.width, fh = box.size.height;
  if (!(fw > 0.0f) || !(fh > 0.0f)) return;
  const double x0 = box.origin.x, y0 = box.origin.y, x1 = x0 + fw, y1 = y0 + fh;
  float ws[4];
  for (size_t i = 0u; i < 4u; ++i) ws[i] = rb.side_present(i) ? std::max(0.0f, rb.sides[i].width) : 0.0f;
  const float fsx = (ws[3] + ws[1] > fw && ws[3] + ws[1] > 0.0f) ? fw / (ws[3] + ws[1]) : 1.0f;
  const float fsy = (ws[0] + ws[2] > fh && ws[0] + ws[2] > 0.0f) ? fh / (ws[0] + ws[2]) : 1.0f;
  const bool has_shape = host::box_shape_active(v.border_shape_bytes);
  const bool curved = has_shape || (std::isfinite(v.border_radius) && v.border_radius > 0.0f);

  bool any_flat = false, any_other = false;
  for (size_t i = 0u; i < 4u; ++i) {
    if (!rb.sides[i].visible()) continue;
    if (rb.is_flat_clipped_side(i)) any_flat = true; else any_other = true;
  }
  if (any_flat) {
    cairo_save(cr);
    if (curved) {
      cairo_set_fill_rule(cr, has_shape && !host::box_shape_is_nonzero(v.border_shape_bytes) ? CAIRO_FILL_RULE_EVEN_ODD : CAIRO_FILL_RULE_WINDING);
      if (!append_outer_contour_cairo(cr, v, box, use_squircle)) { cairo_restore(cr); goto curved_pass; }
      cairo_clip(cr);
    }
    for (size_t i = 0u; i < 4u; ++i) {
      if (!rb.is_flat_clipped_side(i)) continue;
      set_cairo_rgba(cr, rb.sides[i].color);
      const double b = curved ? 1.0 : 0.0;
      const double wt = ws[0] * fsy, wr = ws[1] * fsx, wb = ws[2] * fsy, wl = ws[3] * fsx;
      if (i == 0u) cairo_rectangle(cr, x0 - b, y0 - b, fw + 2.0 * b, wt + b + (wt >= fh ? b : 0.0));
      else if (i == 1u) { const double far = wr >= fw ? b : 0.0; cairo_rectangle(cr, x1 - wr - far, y0 - b, wr + b + far, fh + 2.0 * b); }
      else if (i == 2u) { const double far = wb >= fh ? b : 0.0; cairo_rectangle(cr, x0 - b, y1 - wb - far, fw + 2.0 * b, wb + b + far); }
      else cairo_rectangle(cr, x0 - b, y0 - b, wl + b + (wl >= fw ? b : 0.0), fh + 2.0 * b);
      cairo_fill(cr);
    }
    cairo_restore(cr);
  }
curved_pass:
  if (!any_other) return;
  float cr4[4] = {}; bool cr_cont = false;
  const bool shape_is_rect = has_shape && host::box_shape_rect_radii(v.border_shape_bytes, fw, fh, cr4, cr_cont);
  const bool uni_w = ws[0] == ws[1] && ws[1] == ws[2] && ws[2] == ws[3];
  const bool exact_off = !has_shape || host::box_shape_offsets_exactly(v.border_shape_bytes);
  const bool per_side_inner = has_shape && exact_off && !uni_w && !shape_is_rect;
  const double half_min = 0.5 * std::min<double>(fw, fh);
  const double cext = has_shape
      ? (shape_is_rect ? std::clamp<double>(std::max({cr4[0], cr4[1], cr4[2], cr4[3]}) * (cr_cont ? 1.53 : 1.0), 0.0, half_min) : half_min)
      : (curved ? std::clamp<double>(v.border_radius * (use_squircle ? 1.53 : 1.0), 0.0, half_min) : 0.0);
  const float iw = fw - ws[3] - ws[1], ih = fh - ws[0] - ws[2];
  const float br_c = std::clamp(std::isfinite(v.border_radius) ? v.border_radius : 0.0f, 0.0f, 0.5f * std::min(fw, fh));
  const bool protrudes = !per_side_inner && !uni_w && iw > 0.0f && ih > 0.0f && (has_shape
      ? (shape_is_rect && (cr_cont || std::max(0.0f, cr4[0] - ws[3]) + std::max(0.0f, cr4[1] - ws[1]) > iw ||
                           std::max(0.0f, cr4[3] - ws[3]) + std::max(0.0f, cr4[2] - ws[1]) > iw ||
                           std::max(0.0f, cr4[0] - ws[0]) + std::max(0.0f, cr4[3] - ws[2]) > ih ||
                           std::max(0.0f, cr4[1] - ws[0]) + std::max(0.0f, cr4[2] - ws[2]) > ih))
      : (use_squircle || std::max(0.0f, br_c - ws[3]) + std::max(0.0f, br_c - ws[1]) > iw ||
         std::max(0.0f, br_c - ws[0]) + std::max(0.0f, br_c - ws[2]) > ih));
  bool solid_done[4] = {false, false, false, false};
  for (size_t i = 0u; i < 4u; ++i) {
    const auto& s = rb.sides[i];
    if (!s.visible() || rb.is_flat_clipped_side(i) || solid_done[i]) continue;
    const bool solid_like = s.style == NV_BORDER_STYLE_SOLID || (s.style == NV_BORDER_STYLE_DOUBLE && s.width < host::kBorderDoubleMinWidth);
    cairo_save(cr);
    set_cairo_rgba(cr, s.color);
    if (solid_like && (!curved || exact_off)) {
      cairo_set_fill_rule(cr, CAIRO_FILL_RULE_WINDING);
      for (size_t j = i; j < 4u; ++j) {
        const auto& sj = rb.sides[j];
        const bool sj_solid = sj.style == NV_BORDER_STYLE_SOLID || (sj.style == NV_BORDER_STYLE_DOUBLE && sj.width < host::kBorderDoubleMinWidth);
        if (!sj.visible() || rb.is_flat_clipped_side(j) || !sj_solid || sj.color != s.color) continue;
        if (per_side_inner && sj.width != s.width) continue;
        append_side_wedge_cairo(cr, box, ws, curved ? cext : 0.0, j);
        solid_done[j] = true;
      }
      if (!curved) { cairo_fill(cr); cairo_restore(cr); continue; }
      cairo_clip(cr);
      if (protrudes) {
        cairo_set_fill_rule(cr, has_shape && !host::box_shape_is_nonzero(v.border_shape_bytes) ? CAIRO_FILL_RULE_EVEN_ODD : CAIRO_FILL_RULE_WINDING);
        if (append_outer_contour_cairo(cr, v, box, use_squircle)) {
          cairo_clip(cr);
          cairo_set_fill_rule(cr, CAIRO_FILL_RULE_EVEN_ODD);
          cairo_rectangle(cr, x0 - 1.0, y0 - 1.0, fw + 2.0, fh + 2.0);
          (void)append_inner_contour_cairo(cr, v, box, ws, use_squircle);
          cairo_fill(cr);
        }
      } else {
        cairo_set_fill_rule(cr, CAIRO_FILL_RULE_EVEN_ODD);
        if (append_outer_contour_cairo(cr, v, box, use_squircle)) {
          if (per_side_inner) (void)append_box_shape_cairo(cr, v.border_shape_bytes, box, s.width);
          else (void)append_inner_contour_cairo(cr, v, box, ws, use_squircle);
          cairo_fill(cr);
        }
      }
      cairo_restore(cr); continue;
    }
    if (curved) { append_side_wedge_cairo(cr, box, ws, cext, i); cairo_clip(cr); }
    auto stroke_contour = [&](float ins, float sw, uint8_t st, bool use_dash) {
      if (has_shape) {
        const bool mid = exact_off && (st == NV_BORDER_STYLE_DASHED || st == NV_BORDER_STYLE_DOTTED);
        const float off = mid ? ins + 0.5f * sw : ins;
        if (!append_box_shape_cairo(cr, v.border_shape_bytes, box, off)) return;
        const float perim = use_dash ? host::box_shape_perimeter(v.border_shape_bytes, box.origin.x, box.origin.y, fw, fh, off) : 0.0f;
        if (!mid) cairo_clip_preserve(cr);
        cairo_set_line_join(cr, CAIRO_LINE_JOIN_ROUND);
        cairo_set_line_width(cr, mid ? double(sw) : 2.0 * double(sw));
        apply_cairo_dash(cr, st, sw, perim, use_dash && rb.has_dash, rb.dash);
        cairo_stroke(cr); return;
      }
      const float mid = ins + 0.5f * sw, rw = fw - 2.0f * mid, rh = fh - 2.0f * mid;
      if (!(rw > 0.0f) || !(rh > 0.0f)) return;
      const float rr = std::max(0.0f, v.border_radius - mid);
      if (use_squircle && rr > 0.0f) (void)append_squircle_cairo(cr, box.origin.x + mid, box.origin.y + mid, rw, rh, rr);
      else append_rrect_cairo(cr, box.origin.x + mid, box.origin.y + mid, rw, rh, rr);
      cairo_set_line_width(cr, double(sw));
      const float perim = use_dash ? host::rrect_perimeter(rw, rh, rr, use_squircle ? NV_CORNER_CURVE_CONTINUOUS : NV_CORNER_CURVE_CIRCULAR) : 0.0f;
      apply_cairo_dash(cr, st, sw, perim, use_dash && rb.has_dash, rb.dash);
      cairo_stroke(cr);
    };
    auto stroke_straight = [&](double o) {
      if (i == 0u) { cairo_move_to(cr, x0, y0 + o); cairo_line_to(cr, x1, y0 + o); }
      else if (i == 1u) { cairo_move_to(cr, x1 - o, y0); cairo_line_to(cr, x1 - o, y1); }
      else if (i == 2u) { cairo_move_to(cr, x0, y1 - o); cairo_line_to(cr, x1, y1 - o); }
      else { cairo_move_to(cr, x0 + o, y0); cairo_line_to(cr, x0 + o, y1); }
      cairo_stroke(cr);
    };
    if (solid_like) {
      stroke_contour(0.0f, s.width, NV_BORDER_STYLE_SOLID, false);
    } else if (s.style == NV_BORDER_STYLE_DOUBLE) {
      const float b = s.width / 3.0f;
      if (curved) { stroke_contour(0.0f, b, NV_BORDER_STYLE_SOLID, false); stroke_contour(s.width - b, b, NV_BORDER_STYLE_SOLID, false); }
      else {
        cairo_set_dash(cr, nullptr, 0, 0.0); cairo_set_line_cap(cr, CAIRO_LINE_CAP_BUTT); cairo_set_line_width(cr, double(b));
        stroke_straight(double(b) * 0.5); stroke_straight(double(s.width) - double(b) * 0.5);
      }
    } else if (curved) {
      stroke_contour(0.0f, s.width, s.style, true);
    } else {
      cairo_set_line_width(cr, double(s.width));
      apply_cairo_dash(cr, s.style, s.width, (i == 0u || i == 2u) ? fw : fh, rb.has_dash, rb.dash);
      stroke_straight(0.5 * double(s.width));
    }
    cairo_restore(cr);
  }
}

void paint_box_shape_band(GtkSnapshot* snapshot, std::span<const uint8_t> bytes, const graphene_rect_t& box,
                          const graphene_rect_t& clip_bounds, float inset_px, float sw, uint32_t rgba,
                          uint8_t style = NV_BORDER_STYLE_SOLID, bool has_dash = false,
                          const host::DashPattern& dash = {}) {
  if (!(sw > 0.0f) || (rgba >> 24u) == 0u || style == NV_BORDER_STYLE_NONE) return;
  if (style == NV_BORDER_STYLE_DOUBLE && sw >= host::kBorderDoubleMinWidth) {
    const float band = sw / 3.0f;
    paint_box_shape_band(snapshot, bytes, box, clip_bounds, inset_px, band, rgba);
    paint_box_shape_band(snapshot, bytes, box, clip_bounds, inset_px + sw - band, band, rgba);
    return;
  }
  cairo_t* cr = gtk_snapshot_append_cairo(snapshot, &clip_bounds);
  cairo_save(cr); cairo_set_fill_rule(cr, host::box_shape_is_nonzero(bytes) ? CAIRO_FILL_RULE_WINDING : CAIRO_FILL_RULE_EVEN_ODD); set_cairo_rgba(cr, rgba); cairo_set_line_join(cr, CAIRO_LINE_JOIN_ROUND);
  const bool dashed = style == NV_BORDER_STYLE_DASHED || style == NV_BORDER_STYLE_DOTTED;
  if (dashed) {
    const float mid = inset_px + 0.5f * sw;
    if (append_box_shape_cairo(cr, bytes, box, mid)) {
      const float perim = host::box_shape_perimeter(bytes, box.origin.x, box.origin.y, box.size.width, box.size.height, mid);
      cairo_set_line_width(cr, static_cast<double>(sw));
      apply_cairo_dash(cr, style, sw, perim, has_dash, dash);
      cairo_stroke(cr); cairo_restore(cr); cairo_destroy(cr); return;
    }
    cairo_new_path(cr);
  }
  if (append_box_shape_cairo(cr, bytes, box, inset_px)) {
    const float perim = dashed ? host::box_shape_perimeter(bytes, box.origin.x, box.origin.y, box.size.width, box.size.height, inset_px) : 0.0f;
    cairo_clip_preserve(cr); cairo_set_line_width(cr, 2.0 * static_cast<double>(sw));
    apply_cairo_dash(cr, style, sw, perim, has_dash, dash);
    cairo_stroke(cr);
  }
  cairo_restore(cr); cairo_destroy(cr);
}

#if NV_GTK_CHECK_VERSION(4, 14, 0)
void stroke_squircle_band(GtkSnapshot* snapshot, float ox, float oy, float fw, float fh, float radius,
                          float expand, float sw, uint32_t rgba, uint8_t style,
                          bool has_dash = false, const host::DashPattern& dash = {}) {
  const float iw = fw + 2.0f * expand, ih = fh + 2.0f * expand;
  if (!(sw > 0.0f) || !(iw > 0.0f) || !(ih > 0.0f) || (rgba >> 24u) == 0u || style == NV_BORDER_STYLE_NONE) return;
  const float rr = radius > 0.0f ? std::max(0.0f, radius + expand) : 0.0f;
  GskPath* bp = build_squircle_gsk_path(ox - expand, oy - expand, iw, ih, rr);
  GskStroke* stroke = gsk_stroke_new(sw);
  if (const auto r = host::resolve_dash_with_dot_eps(style, sw, host::rrect_perimeter(iw, ih, rr, NV_CORNER_CURVE_CONTINUOUS), has_dash, dash)) {
    const float pat[2] = {r->on, r->off};
    gsk_stroke_set_dash(stroke, pat, 2u);
    gsk_stroke_set_line_cap(stroke, r->cap == NV_STROKE_CAP_ROUND ? GSK_LINE_CAP_ROUND
                                    : r->cap == NV_STROKE_CAP_SQUARE ? GSK_LINE_CAP_SQUARE : GSK_LINE_CAP_BUTT);
  }
  const GdkRGBA col = gdk_rgba(rgba);
  gtk_snapshot_append_stroke(snapshot, bp, stroke, &col);
  gsk_path_unref(bp); gsk_stroke_free(stroke);
}
#endif

}  // namespace

void paint_box_shape_borders_and_rings(GtkSnapshot* snapshot, const GtkNodeView& v, const graphene_rect_t& bounds) {
  const float ox = bounds.origin.x, oy = bounds.origin.y, fw = bounds.size.width, fh = bounds.size.height;
  const auto& rb = v.resolved_borders;
  if (rb.has_visible_border()) {
    if (rb.is_uniform_border()) {
      const auto& s0 = rb.sides[0];
      const float bw = s0.visible() ? std::min(s0.width, std::min(fw, fh) * 0.5f) : 0.0f;
      if (bw > 0.0f) paint_box_shape_band(snapshot, v.border_shape_bytes, bounds, bounds, 0.0f, bw, s0.color, s0.style, rb.has_dash, rb.dash);
    } else {
      cairo_t* cr = gtk_snapshot_append_cairo(snapshot, &bounds);
      draw_per_side_cairo(cr, v, bounds, false);
      cairo_destroy(cr);
    }
  }
  if (rb.has_visible_ring()) {
    const auto& rg = rb.ring;
    const float off = rg.offset_width > 0.0f ? rg.offset_width : 0.0f, pad = rg.inset ? 0.0f : (off + rg.width + 2.0f);
    const graphene_rect_t rbounds = rg.inset ? bounds : GRAPHENE_RECT_INIT(ox - pad, oy - pad, fw + 2.0f * pad, fh + 2.0f * pad);
    if (off > 0.0f && (rg.offset_color >> 24u) != 0u) paint_box_shape_band(snapshot, v.border_shape_bytes, bounds, rbounds, rg.inset ? 0.0f : -off, off, rg.offset_color);
    paint_box_shape_band(snapshot, v.border_shape_bytes, bounds, rbounds, rg.inset ? off : -(off + rg.width), rg.width, rg.color);
  }
  if (v.outline_style != NV_BORDER_STYLE_NONE && v.outline_width > 0.0f && (v.outline_color >> 24u) != 0u) {
    const float ow = v.outline_width, off = std::isfinite(v.outline_offset) ? v.outline_offset : 0.0f;
    const float pad = std::max(0.0f, off + ow) + ow + 2.0f;
    paint_box_shape_band(snapshot, v.border_shape_bytes, bounds, GRAPHENE_RECT_INIT(ox - pad, oy - pad, fw + 2.0f * pad, fh + 2.0f * pad), -(off + ow), ow, v.outline_color, v.outline_style);
  }
}

void paint_squircle_borders(GtkSnapshot* snapshot, const GtkNodeView& v, const graphene_rect_t& bounds) {
#if NV_GTK_CHECK_VERSION(4, 14, 0)
  const auto& rb = v.resolved_borders;
  if (!rb.has_visible_border()) return;
  if (!rb.is_uniform_border()) { cairo_t* cr = gtk_snapshot_append_cairo(snapshot, &bounds); draw_per_side_cairo(cr, v, bounds, true); cairo_destroy(cr); return; }
  const auto& s0 = rb.sides[0];
  if (!s0.visible()) return;
  const float ox = bounds.origin.x, oy = bounds.origin.y, fw = bounds.size.width, fh = bounds.size.height;
  const float bw = std::min(s0.width, std::min(fw, fh) * 0.5f);
  if (s0.style == NV_BORDER_STYLE_DOUBLE && bw >= host::kBorderDoubleMinWidth) {
    const float b = bw / 3.0f;
    stroke_squircle_band(snapshot, ox, oy, fw, fh, v.border_radius, -b * 0.5f, b, s0.color, NV_BORDER_STYLE_SOLID);
    stroke_squircle_band(snapshot, ox, oy, fw, fh, v.border_radius, -(bw - b * 0.5f), b, s0.color, NV_BORDER_STYLE_SOLID);
  } else if (bw > 0.0f) {
    stroke_squircle_band(snapshot, ox, oy, fw, fh, v.border_radius, -bw * 0.5f, bw, s0.color, s0.style, rb.has_dash, rb.dash);
  }
#else
  (void)snapshot; (void)v; (void)bounds;
#endif
}

void paint_rrect_borders(GtkSnapshot* snapshot, const GtkNodeView& v, const graphene_rect_t& bounds) {
  const auto& rb = v.resolved_borders;
  if (!rb.has_visible_border()) return;
  const float ox = bounds.origin.x, oy = bounds.origin.y, fw = bounds.size.width, fh = bounds.size.height;
  cairo_t* cr = gtk_snapshot_append_cairo(snapshot, &bounds);
  cairo_save(cr);
  if (!rb.is_uniform_border()) {
    draw_per_side_cairo(cr, v, bounds, false);
    cairo_restore(cr); cairo_destroy(cr); return;
  }
  const auto& s0 = rb.sides[0];
  const float bw = s0.visible() ? std::min(s0.width, std::min(fw, fh) * 0.5f) : 0.0f;
  if (bw > 0.0f) {
    set_cairo_rgba(cr, s0.color);
    if (s0.style == NV_BORDER_STYLE_SOLID) {
      cairo_set_fill_rule(cr, CAIRO_FILL_RULE_EVEN_ODD);
      append_rrect_cairo(cr, ox, oy, fw, fh, v.border_radius);
      if (fw > 2.0f * bw && fh > 2.0f * bw) {
        append_rrect_cairo(cr, ox + bw, oy + bw, fw - 2.0f * bw, fh - 2.0f * bw, std::max(0.0f, v.border_radius - bw));
      }
      cairo_fill(cr);
    } else if (s0.style == NV_BORDER_STYLE_DOUBLE && bw >= host::kBorderDoubleMinWidth) {
      const float b = bw / 3.0f;
      cairo_set_line_width(cr, static_cast<double>(b));
      for (const float ins : {b * 0.5f, bw - b * 0.5f}) {
        if (fw > 2.0f * ins && fh > 2.0f * ins) { append_rrect_cairo(cr, ox + ins, oy + ins, fw - 2.0f * ins, fh - 2.0f * ins, std::max(0.0f, v.border_radius - ins)); cairo_stroke(cr); }
      }
    } else if (fw > bw && fh > bw) {
      const float h = 0.5f * bw, rr = std::max(0.0f, v.border_radius - h);
      cairo_set_line_width(cr, static_cast<double>(bw));
      apply_cairo_dash(cr, s0.style, bw, host::rrect_perimeter(fw - bw, fh - bw, rr, NV_CORNER_CURVE_CIRCULAR), rb.has_dash, rb.dash);
      append_rrect_cairo(cr, ox + h, oy + h, fw - bw, fh - bw, rr);
      cairo_stroke(cr);
    }
  }
  cairo_restore(cr); cairo_destroy(cr);
}

void paint_edge_stripe(GtkSnapshot* snapshot, const GtkNodeView& v, const graphene_rect_t& bounds) {
  const auto& rb = v.resolved_borders;
  if (!rb.has_visible_stripe() || !(bounds.size.width > 0.0f) || !(bounds.size.height > 0.0f)) return;
  float bw[4];
  for (size_t i = 0u; i < 4u; ++i) bw[i] = rb.side_present(i) ? std::max(0.0f, rb.sides[i].width) : 0.0f;
  const float pad_w = bounds.size.width - bw[3] - bw[1], pad_h = bounds.size.height - bw[0] - bw[2];
  if (!(pad_w > 0.0f) || !(pad_h > 0.0f)) return;
  const double px = bounds.origin.x + bw[3], py = bounds.origin.y + bw[0];
  const double sw = rb.stripe.width;
  const bool has_shape = host::box_shape_active(v.border_shape_bytes);
  const bool curved = has_shape || v.border_radius > 0.0f;
  const double b = curved ? 1.0 : 0.0;
  double sx = px - b, sy = py - b, sw_r = pad_w + 2.0 * b, sh_r = pad_h + 2.0 * b;
  if (rb.stripe.side == 0u) { const double t = std::min<double>(sw, pad_h); sh_r = t + b + (sw >= pad_h ? b : 0.0); }
  else if (rb.stripe.side == 1u) { const double t = std::min<double>(sw, pad_w), far = sw >= pad_w ? b : 0.0; sx = px + pad_w - t - far; sw_r = t + b + far; }
  else if (rb.stripe.side == 2u) { const double t = std::min<double>(sw, pad_h), far = sw >= pad_h ? b : 0.0; sy = py + pad_h - t - far; sh_r = t + b + far; }
  else { const double t = std::min<double>(sw, pad_w); sw_r = t + b + (sw >= pad_w ? b : 0.0); }
  if (!(sw_r > 0.0) || !(sh_r > 0.0)) return;
  const bool squircle = !has_shape && v.corner_curve == NV_CORNER_CURVE_CONTINUOUS && v.border_radius > 0.0f;
  const bool has_border = bw[0] > 0.0f || bw[1] > 0.0f || bw[2] > 0.0f || bw[3] > 0.0f;
  cairo_t* cr = gtk_snapshot_append_cairo(snapshot, &bounds);
  cairo_save(cr);
  if (curved) {
    cairo_set_fill_rule(cr, has_shape && !host::box_shape_is_nonzero(v.border_shape_bytes) ? CAIRO_FILL_RULE_EVEN_ODD : CAIRO_FILL_RULE_WINDING);
    const bool ok = has_border ? append_inner_contour_cairo(cr, v, bounds, bw, squircle, rb.uniform_width())
                               : append_outer_contour_cairo(cr, v, bounds, squircle);
    if (!ok) { cairo_restore(cr); cairo_destroy(cr); return; }
    cairo_clip(cr);
    if (has_border && has_shape) {
      cairo_rectangle(cr, px, py, pad_w, pad_h); cairo_clip(cr);
    }
  }
  set_cairo_rgba(cr, rb.stripe.color);
  cairo_rectangle(cr, sx, sy, sw_r, sh_r);
  cairo_fill(cr);
  cairo_restore(cr);
  cairo_destroy(cr);
}

void paint_squircle_ring(GtkSnapshot* snapshot, const GtkNodeView& v, const graphene_rect_t& bounds) {
#if NV_GTK_CHECK_VERSION(4, 14, 0)
  if (!v.resolved_borders.has_visible_ring()) return;
  const auto& rg = v.resolved_borders.ring;
  const float off = rg.offset_width > 0.0f ? rg.offset_width : 0.0f, sign = rg.inset ? -1.0f : 1.0f;
  if (off > 0.0f && (rg.offset_color >> 24u) != 0u) {
    stroke_squircle_band(snapshot, bounds.origin.x, bounds.origin.y, bounds.size.width, bounds.size.height, v.border_radius, sign * (off * 0.5f), off, rg.offset_color, NV_BORDER_STYLE_SOLID);
  }
  stroke_squircle_band(snapshot, bounds.origin.x, bounds.origin.y, bounds.size.width, bounds.size.height, v.border_radius, sign * (off + rg.width * 0.5f), rg.width, rg.color, NV_BORDER_STYLE_SOLID);
#else
  (void)snapshot; (void)v; (void)bounds;
#endif
}

void paint_squircle_outline(GtkSnapshot* snapshot, const GtkNodeView& v, const graphene_rect_t& bounds) {
#if NV_GTK_CHECK_VERSION(4, 14, 0)
  if (v.outline_style == NV_BORDER_STYLE_NONE || !(v.outline_width > 0.0f) || (v.outline_color >> 24u) == 0u) return;
  const float ox = bounds.origin.x, oy = bounds.origin.y, fw = bounds.size.width, fh = bounds.size.height;
  const float ow = v.outline_width, off = std::isfinite(v.outline_offset) ? v.outline_offset : 0.0f;
  auto stroke_one = [&](float w, float o, uint8_t st) {
    const auto os = host::outline_stroke_shape(ox, oy, fw, fh, v.border_radius, w, o);
    if (!os.empty()) stroke_squircle_band(snapshot, os.x, os.y, os.width, os.height, os.radius, 0.0f, os.stroke_width, v.outline_color, st);
  };
  if (v.outline_style == NV_BORDER_STYLE_DOUBLE && ow >= host::kBorderDoubleMinWidth) {
    const float b = ow / 3.0f;
    stroke_one(b, off, NV_BORDER_STYLE_SOLID);
    stroke_one(b, off + ow - b, NV_BORDER_STYLE_SOLID);
  } else {
    stroke_one(ow, off, v.outline_style);
  }
#else
  (void)snapshot; (void)v; (void)bounds;
#endif
}

}  // namespace nv::gtk::gtk_internal
