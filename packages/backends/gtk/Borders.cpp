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

#if NV_GTK_CHECK_VERSION(4, 10, 0) && !defined(NV_GTK_FORCE_PRE_4_10_SHAPE_SHADOWS)
bool append_squircle_cairo(cairo_t* cr, float x, float y, float w, float h, float radius) {
  if (!(w > 0.0f) || !(h > 0.0f)) return false;
  host::emit_continuous_rrect(x, y, w, h, std::max(0.0f, radius),
      [&](float px, float py) { cairo_move_to(cr, px, py); },
      [&](float px, float py) { cairo_line_to(cr, px, py); },
      [&](float a, float b, float c, float d, float px, float py) { cairo_curve_to(cr, a, b, c, d, px, py); },
      [&]() { cairo_close_path(cr); });
  return true;
}
#endif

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

void draw_per_side_cairo(cairo_t* cr, const graphene_rect_t& box, const host::ResolvedBoxBorders& rb) {
  const double x0 = box.origin.x, y0 = box.origin.y, x1 = x0 + box.size.width, y1 = y0 + box.size.height;
  const float hm = 0.5f * std::min(box.size.width, box.size.height);
  float ws[4];
  for (int i = 0; i < 4; ++i) ws[i] = rb.sides[static_cast<size_t>(i)].visible() ? std::min(rb.sides[static_cast<size_t>(i)].width, hm) : 0.0f;
  const double ix0 = x0 + ws[3], iy0 = y0 + ws[0], ix1 = x1 - ws[1], iy1 = y1 - ws[2];
  const double q[4][4][2] = {{{x0,y0},{x1,y0},{ix1,iy0},{ix0,iy0}}, {{x1,y0},{x1,y1},{ix1,iy1},{ix1,iy0}},
                             {{x0,y1},{x1,y1},{ix1,iy1},{ix0,iy1}}, {{x0,y0},{ix0,iy0},{ix0,iy1},{x0,y1}}};
  for (int i = 0; i < 4; ++i) {
    const auto& s = rb.sides[static_cast<size_t>(i)];
    const float w = ws[i];
    if (!s.visible() || !(w > 0.0f)) continue;
    set_cairo_rgba(cr, s.color);
    auto stroke_side = [&](double o) {
      if (i == 0) { cairo_move_to(cr, x0, y0 + o); cairo_line_to(cr, x1, y0 + o); }
      else if (i == 1) { cairo_move_to(cr, x1 - o, y0); cairo_line_to(cr, x1 - o, y1); }
      else if (i == 2) { cairo_move_to(cr, x0, y1 - o); cairo_line_to(cr, x1, y1 - o); }
      else { cairo_move_to(cr, x0 + o, y0); cairo_line_to(cr, x0 + o, y1); }
      cairo_stroke(cr);
    };
    if (s.style == NV_BORDER_STYLE_SOLID || (s.style == NV_BORDER_STYLE_DOUBLE && w < host::kBorderDoubleMinWidth)) {
      cairo_new_path(cr); cairo_move_to(cr, q[i][0][0], q[i][0][1]);
      for (int k = 1; k < 4; ++k) cairo_line_to(cr, q[i][k][0], q[i][k][1]);
      cairo_close_path(cr); cairo_fill(cr);
    } else if (s.style == NV_BORDER_STYLE_DOUBLE) {
      const double b = static_cast<double>(w) / 3.0;
      cairo_set_dash(cr, nullptr, 0, 0.0); cairo_set_line_cap(cr, CAIRO_LINE_CAP_BUTT); cairo_set_line_width(cr, b);
      for (const double o : {b * 0.5, static_cast<double>(w) - b * 0.5}) stroke_side(o);
    } else {
      cairo_set_line_width(cr, static_cast<double>(w));
      apply_cairo_dash(cr, s.style, w, (i == 0 || i == 2) ? box.size.width : box.size.height, rb.has_dash, rb.dash);
      stroke_side(0.5 * static_cast<double>(w));
    }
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

void box_blur_1d(const uint8_t* src, int s_st, int s_sp, uint8_t* dst, int d_st, int d_sp,
                 int n, int count, int r, bool clamp, bool inv) noexcept {
  const int denom = 2 * r + 1;
  for (int row = 0; row < count; ++row) {
    const uint8_t* s = src + static_cast<size_t>(row) * static_cast<size_t>(s_st);
    uint8_t* d = dst + static_cast<size_t>(row) * static_cast<size_t>(d_st);
    auto at = [&](int i) noexcept -> int { return i < 0 ? (clamp ? s[0] : 0) : (i >= n ? (clamp ? s[(n - 1) * s_sp] : 0) : s[i * s_sp]); };
    int sum = 0;
    for (int k = -r; k <= r; ++k) sum += at(k);
    for (int i = 0; i < n; ++i) {
      const int v = (sum + denom / 2) / denom;
      d[i * d_sp] = static_cast<uint8_t>(inv ? (255 - v) : v);
      sum += at(i + r + 1) - at(i - r);
    }
  }
}

bool box_shape_bounds(std::span<const uint8_t> bytes, const graphene_rect_t& box, float inset_px, graphene_rect_t& out) {
  float x0 = INFINITY, y0 = INFINITY, x1 = -INFINITY, y1 = -INFINITY;
  auto pt = [&](float x, float y) noexcept {
    x0 = std::min(x0, x); y0 = std::min(y0, y);
    x1 = std::max(x1, x); y1 = std::max(y1, y);
  };
  const bool ok = host::resolve_box_shape(
      bytes, box.origin.x, box.origin.y, box.size.width, box.size.height, inset_px,
      [&](uint8_t verb, const float* c) {
        if (verb == NV_PATH_VERB_MOVE_TO || verb == NV_PATH_VERB_LINE_TO) pt(c[0], c[1]);
        else if (verb == NV_PATH_VERB_CUBIC_TO) { pt(c[0], c[1]); pt(c[2], c[3]); pt(c[4], c[5]); }
      });
  if (!ok || !(x1 > x0) || !(y1 > y0)) return false;
  out = GRAPHENE_RECT_INIT(x0, y0, x1 - x0, y1 - y0);
  return true;
}

void blur_a8_box3(cairo_surface_t* surf, double sigma, bool inv_clamp) {
  cairo_surface_flush(surf);
  const int w = cairo_image_surface_get_width(surf), h = cairo_image_surface_get_height(surf), st = cairo_image_surface_get_stride(surf);
  uint8_t* data = cairo_image_surface_get_data(surf);
  if (data == nullptr || w <= 0 || h <= 0) return;
  if (!(sigma >= 0.25)) {
    if (inv_clamp) {
      for (int y = 0; y < h; ++y) for (int x = 0; x < w; ++x) data[static_cast<size_t>(y) * static_cast<size_t>(st) + static_cast<size_t>(x)] ^= 0xFFu;
      cairo_surface_mark_dirty(surf);
    }
    return;
  }
  int wl = static_cast<int>(std::floor(std::sqrt(4.0 * sigma * sigma + 1.0)));
  wl = std::max(1, (wl & 1) == 0 ? wl - 1 : wl);
  const int wu = wl + 2;
  const int m = std::clamp(static_cast<int>(std::lround((3.0 * (wu * wu - 1) - 12.0 * sigma * sigma) / (4.0 * wl + 4.0))), 0, 3);
  thread_local std::vector<uint8_t> tmp;
  tmp.resize(static_cast<size_t>(w) * static_cast<size_t>(h));
  for (int pass = 0; pass < 3; ++pass) {
    const int r = ((pass < m ? wl : wu) - 1) / 2;
    box_blur_1d(data, st, 1, tmp.data(), w, 1, w, h, r, inv_clamp, false);
    box_blur_1d(tmp.data(), 1, w, data, 1, st, h, w, r, inv_clamp, pass == 2 && inv_clamp);
  }
  cairo_surface_mark_dirty(surf);
}

}  // namespace

void paint_box_shape_shadows_cairo(GtkSnapshot* snapshot, std::span<const uint8_t> shape_bytes,
                                   std::span<const host::BoxShadow> shadows, const graphene_rect_t& box,
                                   float bw, bool inset) {
  const float ox = box.origin.x, oy = box.origin.y, fw = box.size.width, fh = box.size.height;
  if (shape_bytes.empty() || shadows.empty() || !(fw > 0.0f) || !(fh > 0.0f)) return;
  for (auto it = shadows.rbegin(); it != shadows.rend(); ++it) {
    const host::BoxShadow& s = *it;
    if (s.inset != inset || (s.color >> 24u) == 0u || !std::isfinite(s.offset_x) || !std::isfinite(s.offset_y) ||
        !std::isfinite(s.blur_radius) || !std::isfinite(s.spread_radius)) continue;
    const float blur = std::max(0.0f, s.blur_radius), sigma = blur * host::kBoxShadowSigmaPerBlur;
    const float pad = std::ceil(blur * host::kBoxShadowExtentPerBlur) + 2.0f;
    const graphene_rect_t shifted = GRAPHENE_RECT_INIT(ox + s.offset_x, oy + s.offset_y, fw, fh);
    const float cast_inset = inset ? bw + s.spread_radius : -s.spread_radius;
    graphene_rect_t buf{};
    if (inset) {
      buf = GRAPHENE_RECT_INIT(ox - pad, oy - pad, fw + 2.0f * pad, fh + 2.0f * pad);
    } else {
      graphene_rect_t cb{};
      if (!box_shape_bounds(shape_bytes, shifted, cast_inset, cb)) continue;
      buf = GRAPHENE_RECT_INIT(cb.origin.x - pad, cb.origin.y - pad, cb.size.width + 2.0f * pad, cb.size.height + 2.0f * pad);
    }
    const graphene_rect_t area = inset ? box : buf;
    cairo_surface_t* surf = nullptr;
    double scale = 1.0;
    bool has_cast = true;
    if (sigma > 0.0f) {
      scale = std::min({2.0, 12.0 / static_cast<double>(sigma), 2048.0 / std::max<double>({1.0, buf.size.width, buf.size.height})});
      if (!std::isfinite(scale) || !(scale > 0.0)) continue;
      surf = cairo_image_surface_create(CAIRO_FORMAT_A8, std::max(1, static_cast<int>(std::ceil(buf.size.width * scale))),
                                        std::max(1, static_cast<int>(std::ceil(buf.size.height * scale))));
      if (cairo_surface_status(surf) != CAIRO_STATUS_SUCCESS) { cairo_surface_destroy(surf); continue; }
      cairo_t* mcr = cairo_create(surf);
      cairo_scale(mcr, scale, scale); cairo_translate(mcr, -static_cast<double>(buf.origin.x), -static_cast<double>(buf.origin.y));
      cairo_set_fill_rule(mcr, host::box_shape_is_nonzero(shape_bytes) ? CAIRO_FILL_RULE_WINDING : CAIRO_FILL_RULE_EVEN_ODD);
      has_cast = append_box_shape_cairo(mcr, shape_bytes, shifted, cast_inset);
      if (has_cast) { cairo_set_source_rgba(mcr, 0.0, 0.0, 0.0, 1.0); cairo_fill(mcr); }
      cairo_destroy(mcr);
      if (!inset && !has_cast) { cairo_surface_destroy(surf); continue; }
      if (has_cast) blur_a8_box3(surf, static_cast<double>(sigma) * scale, inset);
    }
    const bool nonzero = host::box_shape_is_nonzero(shape_bytes);
    auto mask_surf = [&](cairo_t* target) {
      cairo_pattern_t* pat = cairo_pattern_create_for_surface(surf);
      cairo_pattern_set_filter(pat, CAIRO_FILTER_BILINEAR);
      cairo_pattern_set_extend(pat, inset ? CAIRO_EXTEND_PAD : CAIRO_EXTEND_NONE);
      cairo_matrix_t m; cairo_matrix_init_scale(&m, scale, scale);
      cairo_matrix_translate(&m, -static_cast<double>(buf.origin.x), -static_cast<double>(buf.origin.y));
      cairo_pattern_set_matrix(pat, &m); cairo_mask(target, pat); cairo_pattern_destroy(pat);
    };
    cairo_t* cr = gtk_snapshot_append_cairo(snapshot, &area);
    cairo_save(cr);
    if (nonzero) {
      cairo_set_fill_rule(cr, CAIRO_FILL_RULE_WINDING);
      if (inset) {
        if (append_box_shape_cairo(cr, shape_bytes, box, bw)) {
          cairo_clip(cr);
          if (surf == nullptr) {
            cairo_push_group(cr); set_cairo_rgba(cr, s.color); cairo_paint(cr);
            cairo_new_path(cr);
            if (append_box_shape_cairo(cr, shape_bytes, shifted, cast_inset)) {
              cairo_set_operator(cr, CAIRO_OPERATOR_DEST_OUT);
              cairo_set_source_rgba(cr, 0.0, 0.0, 0.0, 1.0); cairo_fill(cr);
            }
            cairo_pop_group_to_source(cr); cairo_paint(cr);
          } else {
            set_cairo_rgba(cr, s.color);
            if (!has_cast) cairo_paint(cr); else mask_surf(cr);
          }
        }
      } else {
        cairo_push_group(cr); set_cairo_rgba(cr, s.color);
        if (surf == nullptr) { if (append_box_shape_cairo(cr, shape_bytes, shifted, cast_inset)) cairo_fill(cr); }
        else { mask_surf(cr); }
        cairo_new_path(cr);
        if (append_box_shape_cairo(cr, shape_bytes, box, 0.0f)) {
          cairo_set_operator(cr, CAIRO_OPERATOR_DEST_OUT);
          cairo_set_source_rgba(cr, 0.0, 0.0, 0.0, 1.0); cairo_fill(cr);
        }
        cairo_pop_group_to_source(cr); cairo_paint(cr);
      }
    } else {
      cairo_set_fill_rule(cr, CAIRO_FILL_RULE_EVEN_ODD);
      if (!inset) cairo_rectangle(cr, area.origin.x, area.origin.y, area.size.width, area.size.height);
      if (append_box_shape_cairo(cr, shape_bytes, box, inset ? bw : 0.0f)) {
        cairo_clip(cr); set_cairo_rgba(cr, s.color);
        if (surf == nullptr) {
          cairo_new_path(cr);
          if (inset) cairo_rectangle(cr, area.origin.x, area.origin.y, area.size.width, area.size.height);
          if (append_box_shape_cairo(cr, shape_bytes, shifted, cast_inset) || inset) cairo_fill(cr);
        } else if (inset && !has_cast) { cairo_paint(cr); }
        else { mask_surf(cr); }
      }
    }
    cairo_restore(cr); cairo_destroy(cr);
    if (surf != nullptr) cairo_surface_destroy(surf);
  }
}

void paint_box_shape_shadows(GtkSnapshot* snapshot, const GtkNodeView& v, const graphene_rect_t& box, float bw, bool inset) {
  const bool use_shape = host::box_shape_active(v.border_shape_bytes);
#if NV_GTK_CHECK_VERSION(4, 10, 0) && !defined(NV_GTK_FORCE_PRE_4_10_SHAPE_SHADOWS)
  const float ox = box.origin.x, oy = box.origin.y, fw = box.size.width, fh = box.size.height;
  const float pw = fw - 2.0f * bw, ph = fh - 2.0f * bw, pr = std::max(0.0f, v.border_radius - bw);
  if (!use_shape && inset && (!(pw > 0.0f) || !(ph > 0.0f))) return;
  const bool nonzero = use_shape && host::box_shape_is_nonzero(v.border_shape_bytes);
  const cairo_fill_rule_t fill_rule = nonzero ? CAIRO_FILL_RULE_WINDING : CAIRO_FILL_RULE_EVEN_ODD;
  for (auto it = v.box_shadows.rbegin(); it != v.box_shadows.rend(); ++it) {
    const host::BoxShadow& s = *it;
    if (s.inset != inset || (s.color >> 24u) == 0u) continue;
    graphene_rect_t area{}, carea{};
    float shift = 0.0f;
    if (use_shape && !inset) {
      graphene_rect_t cb{};
      if (!box_shape_bounds(v.border_shape_bytes, box, -s.spread_radius, cb)) continue;
      const float pad = std::ceil(std::max(0.0f, s.blur_radius) * host::kBoxShadowExtentPerBlur) + 2.0f;
      area = GRAPHENE_RECT_INIT(cb.origin.x + s.offset_x - pad, cb.origin.y + s.offset_y - pad,
                                cb.size.width + 2.0f * pad, cb.size.height + 2.0f * pad);
      shift = std::max(area.size.width, cb.size.width) + std::fabs(s.offset_x) + pad + 16.0f;
      carea = GRAPHENE_RECT_INIT(cb.origin.x - shift - 2.0f, cb.origin.y - 2.0f, cb.size.width + 4.0f, cb.size.height + 4.0f);
    } else {
      const float reach = s.blur_radius * host::kBoxShadowExtentPerBlur + std::fabs(s.spread_radius) + std::fabs(s.offset_x) + std::fabs(s.offset_y) + 2.0f;
      area = GRAPHENE_RECT_INIT(ox - reach, oy - reach, fw + 2.0f * reach, fh + 2.0f * reach);
      shift = area.size.width + 16.0f;
      carea = GRAPHENE_RECT_INIT(area.origin.x - shift, area.origin.y, area.size.width, area.size.height);
    }
    gtk_snapshot_push_mask(snapshot, GSK_MASK_MODE_ALPHA);
    cairo_t* mask = gtk_snapshot_append_cairo(snapshot, &area);
    cairo_set_fill_rule(mask, fill_rule);
    cairo_set_source_rgba(mask, 0.0, 0.0, 0.0, 1.0);
    if (!inset && nonzero) {
      cairo_push_group(mask); cairo_set_source_rgba(mask, 0.0, 0.0, 0.0, 1.0);
      cairo_rectangle(mask, area.origin.x, area.origin.y, area.size.width, area.size.height);
      cairo_fill(mask); cairo_set_operator(mask, CAIRO_OPERATOR_DEST_OUT);
      if (append_box_shape_cairo(mask, v.border_shape_bytes, box, 0.0f)) cairo_fill(mask);
      cairo_pop_group_to_source(mask); cairo_paint(mask);
    } else {
      if (!inset) cairo_rectangle(mask, area.origin.x, area.origin.y, area.size.width, area.size.height);
      if (use_shape) (void)append_box_shape_cairo(mask, v.border_shape_bytes, box, inset ? bw : 0.0f);
      else if (inset) (void)append_squircle_cairo(mask, ox + bw, oy + bw, pw, ph, pr);
      else (void)append_squircle_cairo(mask, ox, oy, fw, fh, v.border_radius);
      cairo_fill(mask);
    }
    cairo_destroy(mask);
    gtk_snapshot_pop(snapshot);
    const GdkRGBA sc = gdk_rgba(s.color);
    const bool push_alpha = sc.alpha < 1.0f;
    if (push_alpha) gtk_snapshot_push_opacity(snapshot, sc.alpha);
    const GskShadow shadow{GdkRGBA{sc.red, sc.green, sc.blue, 1.0f}, use_shape ? (s.offset_x + shift) : shift, use_shape ? s.offset_y : 0.0f, s.blur_radius};
    gtk_snapshot_push_shadow(snapshot, &shadow, 1u);
    const graphene_rect_t sbox = GRAPHENE_RECT_INIT(ox - shift, oy, fw, fh);
    cairo_t* cr = gtk_snapshot_append_cairo(snapshot, &carea);
    cairo_set_fill_rule(cr, fill_rule);
    cairo_set_source_rgba(cr, 0.0, 0.0, 0.0, 1.0);
    if (inset && nonzero) {
      cairo_push_group(cr); cairo_set_source_rgba(cr, 0.0, 0.0, 0.0, 1.0);
      cairo_rectangle(cr, carea.origin.x, carea.origin.y, carea.size.width, carea.size.height);
      cairo_fill(cr); cairo_set_operator(cr, CAIRO_OPERATOR_DEST_OUT);
      if (append_box_shape_cairo(cr, v.border_shape_bytes, sbox, bw + s.spread_radius)) cairo_fill(cr);
      cairo_pop_group_to_source(cr); cairo_paint(cr);
    } else {
      if (inset) cairo_rectangle(cr, carea.origin.x, carea.origin.y, carea.size.width, carea.size.height);
      if (use_shape) (void)append_box_shape_cairo(cr, v.border_shape_bytes, sbox, inset ? bw + s.spread_radius : -s.spread_radius);
      else {
        const auto sh = inset ? host::box_shadow_shape(s, pw, ph, pr) : host::box_shadow_shape(s, fw, fh, v.border_radius);
        if (!sh.empty()) (void)append_squircle_cairo(cr, (inset ? ox + bw : ox) - shift + sh.x, (inset ? oy + bw : oy) + sh.y, sh.width, sh.height, sh.radius);
      }
      cairo_fill(cr);
    }
    cairo_destroy(cr);
    gtk_snapshot_pop(snapshot);
    if (push_alpha) gtk_snapshot_pop(snapshot);
    gtk_snapshot_pop(snapshot);
  }
#else
  if (use_shape) paint_box_shape_shadows_cairo(snapshot, v.border_shape_bytes, v.box_shadows, box, bw, inset);
#endif
}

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
      cairo_save(cr); cairo_set_fill_rule(cr, host::box_shape_is_nonzero(v.border_shape_bytes) ? CAIRO_FILL_RULE_WINDING : CAIRO_FILL_RULE_EVEN_ODD);
      if (append_box_shape_cairo(cr, v.border_shape_bytes, bounds, 0.0f)) { cairo_clip(cr); draw_per_side_cairo(cr, bounds, rb); }
      cairo_restore(cr); cairo_destroy(cr);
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
  if (!rb.is_uniform_border()) { cairo_t* cr = gtk_snapshot_append_cairo(snapshot, &bounds); draw_per_side_cairo(cr, bounds, rb); cairo_destroy(cr); return; }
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
    if (v.border_radius > 0.0f) { append_rrect_cairo(cr, ox, oy, fw, fh, v.border_radius); cairo_clip(cr); }
    draw_per_side_cairo(cr, bounds, rb);
    cairo_restore(cr); cairo_destroy(cr); return;
  }
  const auto& s0 = rb.sides[0];
  const float bw = s0.visible() ? std::min(s0.width, std::min(fw, fh) * 0.5f) : 0.0f;
  if (bw > 0.0f) {
    set_cairo_rgba(cr, s0.color);
    if (s0.style == NV_BORDER_STYLE_DOUBLE && bw >= host::kBorderDoubleMinWidth) {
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
