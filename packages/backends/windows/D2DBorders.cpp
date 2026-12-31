// Direct2D borders (uniform, flat-clipped isolated, curved mitered rings), `EdgeStripe`, focus rings, and outlines.
#include <nv/windows/d2d_internal.hpp>

#include <algorithm>
#include <cmath>
#include <initializer_list>

namespace nv::win::d2d_internal {

namespace {

void stroke_rect_or_rrect(ID2D1RenderTarget* rt, ID2D1Factory* factory, ID2D1SolidColorBrush* brush,
                          const Rect& rect, float radius, bool continuous, float width,
                          ID2D1StrokeStyle* stroke_style = nullptr) {
  if (rect.empty() || !(width > 0.0f)) return;
  if (radius > 0.0f && continuous) {
    if (ID2D1PathGeometry* g = build_continuous_rrect_geometry(factory, rect, radius)) {
      rt->DrawGeometry(g, brush, width, stroke_style);
      g->Release();
    }
  } else if (radius > 0.0f) {
    rt->DrawRoundedRectangle(D2D1::RoundedRect(to_d2d(rect), radius, radius), brush, width, stroke_style);
  } else {
    rt->DrawRectangle(to_d2d(rect), brush, width, stroke_style);
  }
}

void stroke_box_shape_band_d2d(ID2D1RenderTarget* rt, ID2D1Factory* factory, ID2D1SolidColorBrush* brush,
                               D2DPaintCache& cache, const Rect& box, const Rect& clip_bounds,
                               std::span<const uint8_t> bytes, float inset_px, float width, uint32_t rgba,
                               uint8_t style, bool has_dash = false, const host::DashPattern& dash = {}) {
  if (!(width > 0.0f) || (rgba >> 24u) == 0u || style == NV_BORDER_STYLE_NONE) return;
  if (style == NV_BORDER_STYLE_DOUBLE && width >= host::kBorderDoubleMinWidth) {
    const float band = width / 3.0f;
    stroke_box_shape_band_d2d(rt, factory, brush, cache, box, clip_bounds, bytes, inset_px, band, rgba, NV_BORDER_STYLE_SOLID);
    stroke_box_shape_band_d2d(rt, factory, brush, cache, box, clip_bounds, bytes, inset_px + width - band, band, rgba, NV_BORDER_STYLE_SOLID);
    return;
  }
  if (style == NV_BORDER_STYLE_DASHED || style == NV_BORDER_STYLE_DOTTED) {
    const float mid_inset = inset_px + 0.5f * width;
    if (ID2D1PathGeometry* mid = build_box_shape_geometry(factory, box, bytes, mid_inset)) {
      const float perim = host::box_shape_perimeter(bytes, box.x, box.y, box.width, box.height, mid_inset);
      brush->SetColor(to_d2d(rgba));
      rt->DrawGeometry(mid, brush, width, cache.border_stroke(factory, style, width, perim, has_dash, dash, true));
      mid->Release();
      return;
    }
  }
  ID2D1PathGeometry* g = build_box_shape_geometry(factory, box, bytes, inset_px);
  if (g == nullptr) return;
  {
    const float perim = (style == NV_BORDER_STYLE_DASHED || style == NV_BORDER_STYLE_DOTTED)
                            ? host::box_shape_perimeter(bytes, box.x, box.y, box.width, box.height, inset_px)
                            : 0.0f;
    D2DGeometryClipGuard guard(rt, g, to_d2d(clip_bounds));
    if (guard.active()) {
      brush->SetColor(to_d2d(rgba));
      rt->DrawGeometry(g, brush, 2.0f * width,
                       cache.border_stroke(factory, style, width, perim, has_dash, dash, true, 2.0f * width));
    }
  }
  g->Release();
}

ID2D1PathGeometry* build_elliptical_rrect_geometry(ID2D1Factory* factory, const Rect& r, float rx[4], float ry[4]) {
  if (factory == nullptr || r.empty()) return nullptr;
  for (int k = 0; k < 4; ++k) if (!(rx[k] > 0.0f && ry[k] > 0.0f)) rx[k] = ry[k] = 0.0f;
  float s = 1.0f;
  auto fit = [&](float span, float a, float b) { if (a + b > span && a + b > 0.0f) s = std::min(s, span / (a + b)); };
  fit(r.width, rx[0], rx[1]); fit(r.width, rx[3], rx[2]); fit(r.height, ry[0], ry[3]); fit(r.height, ry[1], ry[2]);
  if (s < 1.0f) for (int k = 0; k < 4; ++k) { rx[k] *= s; ry[k] *= s; }
  ID2D1PathGeometry* pg = nullptr;
  ID2D1GeometrySink* sink = nullptr;
  if (FAILED(factory->CreatePathGeometry(&pg)) || FAILED(pg->Open(&sink))) {
    if (pg != nullptr) pg->Release();
    return nullptr;
  }
  constexpr float kO = 1.0f - 0.5522847498307936f;
  const float x0 = r.x, y0 = r.y, x1 = r.right(), y1 = r.bottom();
  sink->BeginFigure({x0 + rx[0], y0}, D2D1_FIGURE_BEGIN_FILLED);
  sink->AddLine({x1 - rx[1], y0});
  if (rx[1] > 0.0f) sink->AddBezier({{x1 - rx[1] * kO, y0}, {x1, y0 + ry[1] * kO}, {x1, y0 + ry[1]}}); else sink->AddLine({x1, y0});
  sink->AddLine({x1, y1 - ry[2]});
  if (rx[2] > 0.0f) sink->AddBezier({{x1, y1 - ry[2] * kO}, {x1 - rx[2] * kO, y1}, {x1 - rx[2], y1}}); else sink->AddLine({x1, y1});
  sink->AddLine({x0 + rx[3], y1});
  if (rx[3] > 0.0f) sink->AddBezier({{x0 + rx[3] * kO, y1}, {x0, y1 - ry[3] * kO}, {x0, y1 - ry[3]}}); else sink->AddLine({x0, y1});
  sink->AddLine({x0, y0 + ry[0]});
  if (rx[0] > 0.0f) sink->AddBezier({{x0, y0 + ry[0] * kO}, {x0 + rx[0] * kO, y0}, {x0 + rx[0], y0}}); else sink->AddLine({x0, y0});
  sink->EndFigure(D2D1_FIGURE_END_CLOSED);
  const HRESULT hr = sink->Close();
  sink->Release();
  if (FAILED(hr)) { pg->Release(); return nullptr; }
  return pg;
}

ID2D1Geometry* build_rrect_or_rect_geometry(ID2D1Factory* factory, const Rect& r, float radius, bool continuous) {
  if (factory == nullptr || r.empty()) return nullptr;
  const float cr = std::clamp(radius, 0.0f, 0.5f * std::min(r.width, r.height));
  if (cr > 0.0f && continuous) {
    if (ID2D1PathGeometry* pg = build_continuous_rrect_geometry(factory, r, cr)) return pg;
  }
  if (cr > 0.0f) {
    ID2D1RoundedRectangleGeometry* rg = nullptr;
    if (SUCCEEDED(factory->CreateRoundedRectangleGeometry(D2D1::RoundedRect(to_d2d(r), cr, cr), &rg))) return rg;
    return nullptr;
  }
  ID2D1RectangleGeometry* g = nullptr;
  return SUCCEEDED(factory->CreateRectangleGeometry(to_d2d(r), &g)) ? g : nullptr;
}

ID2D1Geometry* build_outer_contour_geometry(ID2D1Factory* factory, const WinNodeVisual& n, const Rect& r,
                                            float radius, bool continuous) {
  if (n.has_border_shape()) return build_box_shape_geometry(factory, r, n.border_shape_bytes, 0.0f);
  return build_rrect_or_rect_geometry(factory, r, radius, continuous);
}

ID2D1Geometry* build_inner_contour_geometry(ID2D1Factory* factory, const WinNodeVisual& n, const Rect& r,
                                            float radius, bool continuous, const float w[4],
                                            float fallback_inset = -1.0f) {
  const float iw = r.width - w[3] - w[1], ih = r.height - w[0] - w[2];
  if (!(iw > 0.0f) || !(ih > 0.0f)) return nullptr;
  const Rect in{r.x + w[3], r.y + w[0], iw, ih};
  const bool uni = w[0] == w[1] && w[1] == w[2] && w[2] == w[3];
  if (n.has_border_shape()) {
    if (!host::box_shape_offsets_exactly(n.border_shape_bytes)) return build_box_shape_geometry(factory, r, n.border_shape_bytes, 0.0f);
    if (uni) return build_box_shape_geometry(factory, r, n.border_shape_bytes, w[0]);
    float cr4[4] = {}; bool cont = false;
    if (host::box_shape_rect_radii(n.border_shape_bytes, r.width, r.height, cr4, cont)) {
      float rx[4] = {std::max(0.0f, cr4[0] - w[3]), std::max(0.0f, cr4[1] - w[1]),
                     std::max(0.0f, cr4[2] - w[1]), std::max(0.0f, cr4[3] - w[3])};
      float ry[4] = {std::max(0.0f, cr4[0] - w[0]), std::max(0.0f, cr4[1] - w[0]),
                     std::max(0.0f, cr4[2] - w[2]), std::max(0.0f, cr4[3] - w[2])};
      return build_elliptical_rrect_geometry(factory, in, rx, ry);
    }
    const float ins = fallback_inset >= 0.0f ? fallback_inset : std::max({w[0], w[1], w[2], w[3]});
    return build_box_shape_geometry(factory, r, n.border_shape_bytes, ins);
  }
  const float br = std::clamp(radius, 0.0f, 0.5f * std::min(r.width, r.height));
  if (!(br > 0.0f)) return build_rrect_or_rect_geometry(factory, in, 0.0f, false);
  if (uni) return build_rrect_or_rect_geometry(factory, in, std::max(0.0f, br - w[0]), continuous);
  float rx[4] = {std::max(0.0f, br - w[3]), std::max(0.0f, br - w[1]), std::max(0.0f, br - w[1]), std::max(0.0f, br - w[3])};
  float ry[4] = {std::max(0.0f, br - w[0]), std::max(0.0f, br - w[0]), std::max(0.0f, br - w[2]), std::max(0.0f, br - w[2])};
  return build_elliptical_rrect_geometry(factory, in, rx, ry);
}

ID2D1Geometry* build_ring_geometry(ID2D1Factory* factory, ID2D1Geometry* outer, ID2D1Geometry* inner) {
  if (outer == nullptr) return nullptr;
  if (inner == nullptr) { outer->AddRef(); return outer; }
  ID2D1PathGeometry* ring = nullptr;
  ID2D1GeometrySink* sink = nullptr;
  if (factory == nullptr || FAILED(factory->CreatePathGeometry(&ring)) || FAILED(ring->Open(&sink))) {
    if (ring != nullptr) ring->Release();
    return nullptr;
  }
  const HRESULT hr = outer->CombineWithGeometry(inner, D2D1_COMBINE_MODE_EXCLUDE, nullptr, sink);
  const HRESULT ch = sink->Close();
  sink->Release();
  if (FAILED(hr) || FAILED(ch)) { ring->Release(); return nullptr; }
  return ring;
}

void add_side_wedge_figure(ID2D1GeometrySink* sink, const Rect& r, const float w[4], float cext, size_t side) {
  const float x0 = r.x, y0 = r.y, rw = r.width, rh = r.height, x1 = r.right(), y1 = r.bottom();
  const float sx = (w[3] + w[1] > rw && w[3] + w[1] > 0.0f) ? rw / (w[3] + w[1]) : 1.0f;
  const float sy = (w[0] + w[2] > rh && w[0] + w[2] > 0.0f) ? rh / (w[0] + w[2]) : 1.0f;
  auto cp = [&](float wx, float wy) noexcept -> D2D1_POINT_2F {
    const float dx = wx * sx, dy = wy * sy;
    if (!(cext > 0.0f)) return {dx, dy};
    if (dx == 0.0f && dy == 0.0f) return {0.0f, 0.0f};
    if (dx == 0.0f) return {0.0f, std::min(std::max(dy, cext), rh)};
    if (dy == 0.0f) return {std::min(std::max(dx, cext), rw), 0.0f};
    const float sc = std::max(cext / std::max(dx, dy), 1.0f);
    return {std::min(dx * sc, rw * 0.5f), std::min(dy * sc, rh * 0.5f)};
  };
  const D2D1_POINT_2F tl = cp(w[3], w[0]), tr = cp(w[1], w[0]), br = cp(w[1], w[2]), bl = cp(w[3], w[2]);
  D2D1_POINT_2F p[4];
  if (side == 0u) { p[0]={x0,y0}; p[1]={x1,y0}; p[2]={x1-tr.x,y0+tr.y}; p[3]={x0+tl.x,y0+tl.y}; }
  else if (side == 1u) { p[0]={x1,y0}; p[1]={x1,y1}; p[2]={x1-br.x,y1-br.y}; p[3]={x1-tr.x,y0+tr.y}; }
  else if (side == 2u) { p[0]={x1,y1}; p[1]={x0,y1}; p[2]={x0+bl.x,y1-bl.y}; p[3]={x1-br.x,y1-br.y}; }
  else { p[0]={x0,y1}; p[1]={x0,y0}; p[2]={x0+tl.x,y0+tl.y}; p[3]={x0+bl.x,y1-bl.y}; }
  sink->BeginFigure(p[0], D2D1_FIGURE_BEGIN_FILLED);
  sink->AddLine(p[1]); sink->AddLine(p[2]); sink->AddLine(p[3]);
  sink->EndFigure(D2D1_FIGURE_END_CLOSED);
}

ID2D1PathGeometry* build_wedge_geometry(ID2D1Factory* factory, const Rect& r, const float w[4],
                                        float cext, uint8_t side_mask) {
  ID2D1PathGeometry* pg = nullptr;
  ID2D1GeometrySink* sink = nullptr;
  if (factory == nullptr || side_mask == 0u || FAILED(factory->CreatePathGeometry(&pg)) || FAILED(pg->Open(&sink))) {
    if (pg != nullptr) pg->Release();
    return nullptr;
  }
  sink->SetFillMode(D2D1_FILL_MODE_WINDING);
  for (size_t i = 0u; i < 4u; ++i) {
    if ((side_mask & (1u << i)) != 0u) add_side_wedge_figure(sink, r, w, cext, i);
  }
  const HRESULT hr = sink->Close();
  sink->Release();
  if (FAILED(hr)) { pg->Release(); return nullptr; }
  return pg;
}

}  // namespace

void paint_edge_stripe_d2d(ID2D1RenderTarget* rt, ID2D1Factory* factory, ID2D1SolidColorBrush* brush,
                           const WinNodeVisual& n, const Rect& r, float radius, bool continuous) {
  const auto& rb = n.resolved_borders;
  if (rt == nullptr || brush == nullptr || !rb.has_visible_stripe() || r.empty()) return;
  float bw[4];
  for (size_t i = 0u; i < 4u; ++i) bw[i] = rb.side_present(i) ? std::max(0.0f, rb.sides[i].width) : 0.0f;
  const float pad_w = r.width - bw[3] - bw[1], pad_h = r.height - bw[0] - bw[2];
  if (!(pad_w > 0.0f) || !(pad_h > 0.0f)) return;
  const Rect pad{r.x + bw[3], r.y + bw[0], pad_w, pad_h};
  const float sw = rb.stripe.width;
  const bool has_border = bw[0] > 0.0f || bw[1] > 0.0f || bw[2] > 0.0f || bw[3] > 0.0f;
  const bool curved = n.has_border_shape() || radius > 0.0f;
  const float b = curved ? 1.0f : 0.0f;
  Rect sr{};
  if (rb.stripe.side == 0u) { const float t = std::min(sw, pad.height); sr = Rect{pad.x - b, pad.y - b, pad.width + 2.0f * b, t + b + (sw >= pad.height ? b : 0.0f)}; }
  else if (rb.stripe.side == 1u) { const float t = std::min(sw, pad.width), fb = sw >= pad.width ? b : 0.0f; sr = Rect{pad.right() - t - fb, pad.y - b, t + b + fb, pad.height + 2.0f * b}; }
  else if (rb.stripe.side == 2u) { const float t = std::min(sw, pad.height), fb = sw >= pad.height ? b : 0.0f; sr = Rect{pad.x - b, pad.bottom() - t - fb, pad.width + 2.0f * b, t + b + fb}; }
  else { const float t = std::min(sw, pad.width); sr = Rect{pad.x - b, pad.y - b, t + b + (sw >= pad.width ? b : 0.0f), pad.height + 2.0f * b}; }
  if (sr.empty()) return;
  brush->SetColor(to_d2d(rb.stripe.color));
  if (!curved) { rt->FillRectangle(to_d2d(sr), brush); return; }
  ID2D1Geometry* clip = has_border
      ? build_inner_contour_geometry(factory, n, r, radius, continuous, bw, rb.uniform_width())
      : build_outer_contour_geometry(factory, n, r, radius, continuous);
  if (clip == nullptr) return;
  D2DGeometryClipGuard guard(rt, clip, to_d2d(r), /*take_mask=*/true);
  if (!guard.active()) return;
  const bool extra_pad_clip = has_border && n.has_border_shape();
  if (extra_pad_clip) rt->PushAxisAlignedClip(to_d2d(pad), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
  rt->FillRectangle(to_d2d(sr), brush);
  if (extra_pad_clip) rt->PopAxisAlignedClip();
}

void paint_box_borders_d2d(ID2D1RenderTarget* rt, ID2D1Factory* factory, ID2D1SolidColorBrush* brush,
                           D2DPaintCache& cache, const WinNodeVisual& n, const Rect& r, float radius,
                           bool continuous) {
  const auto& rb = n.resolved_borders;
  if (!rb.has_visible_border() || r.empty()) return;
  const float half_min = 0.5f * std::min(r.width, r.height);
  if (n.has_border_shape() && rb.is_uniform_border()) {
    const auto& s0 = rb.sides[0];
    const float bw = s0.visible() ? std::min(s0.width, half_min) : 0.0f;
    if (bw > 0.0f) stroke_box_shape_band_d2d(rt, factory, brush, cache, r, r, n.border_shape_bytes, 0.0f, bw, s0.color, s0.style, rb.has_dash, rb.dash);
    return;
  }
  if (!n.has_border_shape() && rb.is_uniform_border()) {
    const auto& s0 = rb.sides[0];
    const float bw = std::min(s0.width, half_min);
    if (!(bw > 0.0f)) return;
    brush->SetColor(to_d2d(s0.color));
    if (s0.style == NV_BORDER_STYLE_DOUBLE && bw >= host::kBorderDoubleMinWidth) {
      const float band = bw / 3.0f;
      for (const float inset : {band * 0.5f, bw - band * 0.5f}) {
        const Rect ir{r.x + inset, r.y + inset, r.width - 2.0f * inset, r.height - 2.0f * inset};
        stroke_rect_or_rrect(rt, factory, brush, ir, std::max(0.0f, radius - inset), continuous, band);
      }
      return;
    }
    const float half = 0.5f * bw, rr = std::max(0.0f, radius - half);
    const Rect ir{r.x + half, r.y + half, r.width - bw, r.height - bw};
    const float perim = host::rrect_perimeter(ir.width, ir.height, rr, continuous ? NV_CORNER_CURVE_CONTINUOUS : NV_CORNER_CURVE_CIRCULAR);
    stroke_rect_or_rrect(rt, factory, brush, ir, rr, continuous, bw, cache.border_stroke(factory, s0.style, bw, perim, rb.has_dash, rb.dash));
    return;
  }
  float ws[4];
  for (size_t i = 0u; i < 4u; ++i) ws[i] = rb.side_present(i) ? std::max(0.0f, rb.sides[i].width) : 0.0f;
  const float x0 = r.x, y0 = r.y, x1 = r.right(), y1 = r.bottom();
  const float fsx = (ws[3] + ws[1] > r.width && ws[3] + ws[1] > 0.0f) ? r.width / (ws[3] + ws[1]) : 1.0f;
  const float fsy = (ws[0] + ws[2] > r.height && ws[0] + ws[2] > 0.0f) ? r.height / (ws[0] + ws[2]) : 1.0f;
  const bool curved = n.has_border_shape() || radius > 0.0f;
  bool any_flat = false, any_other = false;
  for (size_t i = 0u; i < 4u; ++i) {
    if (!rb.sides[i].visible()) continue;
    if (rb.is_flat_clipped_side(i)) any_flat = true; else any_other = true;
  }
  if (any_flat) {
    D2DGeometryClipGuard outer_clip;
    bool clip_ok = true;
    if (curved) {
      ID2D1Geometry* mask = build_outer_contour_geometry(factory, n, r, radius, continuous);
      if (mask != nullptr) { outer_clip = D2DGeometryClipGuard(rt, mask, to_d2d(r), true); clip_ok = outer_clip.active(); }
      else clip_ok = false;
    }
    if (clip_ok) {
      const float b = curved ? 1.0f : 0.0f;
      for (size_t i = 0u; i < 4u; ++i) {
        if (!rb.is_flat_clipped_side(i)) continue;
        brush->SetColor(to_d2d(rb.sides[i].color));
        const float wt = ws[0] * fsy, wr = ws[1] * fsx, wb = ws[2] * fsy, wl = ws[3] * fsx;
        const D2D1_RECT_F strip = i == 0u ? D2D1::RectF(x0 - b, y0 - b, x1 + b, y0 + wt + (wt >= r.height ? b : 0.0f))
                                : i == 1u ? D2D1::RectF(x1 - wr - (wr >= r.width ? b : 0.0f), y0 - b, x1 + b, y1 + b)
                                : i == 2u ? D2D1::RectF(x0 - b, y1 - wb - (wb >= r.height ? b : 0.0f), x1 + b, y1 + b)
                                          : D2D1::RectF(x0 - b, y0 - b, x0 + wl + (wl >= r.width ? b : 0.0f), y1 + b);
        rt->FillRectangle(strip, brush);
      }
    }
  }
  if (!any_other) return;
  const bool exact_off = !n.has_border_shape() || host::box_shape_offsets_exactly(n.border_shape_bytes);
  Microsoft::WRL::ComPtr<ID2D1Geometry> outer, shared_ring;
  if (curved) {
    outer.Attach(build_outer_contour_geometry(factory, n, r, radius, continuous));
    if (!outer) return;
  }
  float cr4[4] = {}; bool cr_cont = false;
  const bool shape_is_rect = n.has_border_shape() && host::box_shape_rect_radii(n.border_shape_bytes, r.width, r.height, cr4, cr_cont);
  const bool uni_w = ws[0] == ws[1] && ws[1] == ws[2] && ws[2] == ws[3];
  const bool per_side_inner = n.has_border_shape() && exact_off && !uni_w && !shape_is_rect;
  const float cext = n.has_border_shape()
      ? (shape_is_rect ? std::clamp(std::max({cr4[0], cr4[1], cr4[2], cr4[3]}) * (cr_cont ? 1.53f : 1.0f), 0.0f, half_min) : half_min)
      : (curved ? std::clamp(radius * (continuous ? 1.53f : 1.0f), 0.0f, half_min) : 0.0f);
  if (curved && exact_off && !per_side_inner) {
    Microsoft::WRL::ComPtr<ID2D1Geometry> inner;
    inner.Attach(build_inner_contour_geometry(factory, n, r, radius, continuous, ws));
    shared_ring.Attach(build_ring_geometry(factory, outer.Get(), inner.Get()));
  }
  bool solid_done[4] = {false, false, false, false};
  for (size_t i = 0u; i < 4u; ++i) {
    const auto& s = rb.sides[i];
    if (!s.visible() || rb.is_flat_clipped_side(i) || solid_done[i]) continue;
    const bool solid_like = s.style == NV_BORDER_STYLE_SOLID || (s.style == NV_BORDER_STYLE_DOUBLE && s.width < host::kBorderDoubleMinWidth);
    brush->SetColor(to_d2d(s.color));
    if (solid_like && (!curved || exact_off)) {
      uint8_t mask = 0u;
      for (size_t j = i; j < 4u; ++j) {
        const auto& sj = rb.sides[j];
        const bool sj_solid = sj.style == NV_BORDER_STYLE_SOLID || (sj.style == NV_BORDER_STYLE_DOUBLE && sj.width < host::kBorderDoubleMinWidth);
        if (!sj.visible() || rb.is_flat_clipped_side(j) || !sj_solid || sj.color != s.color) continue;
        if (per_side_inner && sj.width != s.width) continue;
        mask = static_cast<uint8_t>(mask | (1u << j));
        solid_done[j] = true;
      }
      ID2D1PathGeometry* wedge = build_wedge_geometry(factory, r, ws, curved ? cext : 0.0f, mask);
      if (wedge == nullptr) continue;
      if (!curved) { rt->FillGeometry(wedge, brush); wedge->Release(); continue; }
      D2DGeometryClipGuard wclip(rt, wedge, to_d2d(r), /*take_mask=*/true);
      if (!wclip.active()) continue;
      if (per_side_inner) {
        Microsoft::WRL::ComPtr<ID2D1Geometry> in_i, ring_i;
        in_i.Attach(build_box_shape_geometry(factory, r, n.border_shape_bytes, s.width));
        ring_i.Attach(build_ring_geometry(factory, outer.Get(), in_i.Get()));
        if (ring_i) rt->FillGeometry(ring_i.Get(), brush);
      } else if (shared_ring) {
        rt->FillGeometry(shared_ring.Get(), brush);
      }
      continue;
    }
    D2DGeometryClipGuard wclip;
    if (curved) {
      ID2D1PathGeometry* wedge = build_wedge_geometry(factory, r, ws, cext, static_cast<uint8_t>(1u << i));
      if (wedge == nullptr) continue;
      wclip = D2DGeometryClipGuard(rt, wedge, to_d2d(r), /*take_mask=*/true);
      if (!wclip.active()) continue;
    }
    auto stroke_curved = [&](float ins, float sw, uint8_t st, bool use_dash) {
      if (n.has_border_shape()) {
        stroke_box_shape_band_d2d(rt, factory, brush, cache, r, r, n.border_shape_bytes, ins, sw, s.color, st, use_dash && rb.has_dash, rb.dash);
        return;
      }
      const float mid = ins + 0.5f * sw, rw_i = r.width - 2.0f * mid, rh_i = r.height - 2.0f * mid;
      if (!(rw_i > 0.0f) || !(rh_i > 0.0f)) return;
      const float rr = std::max(0.0f, radius - mid);
      const float perim = use_dash ? host::rrect_perimeter(rw_i, rh_i, rr, continuous ? NV_CORNER_CURVE_CONTINUOUS : NV_CORNER_CURVE_CIRCULAR) : 0.0f;
      stroke_rect_or_rrect(rt, factory, brush, Rect{r.x + mid, r.y + mid, rw_i, rh_i}, rr, continuous, sw,
                           cache.border_stroke(factory, st, sw, perim, use_dash && rb.has_dash, rb.dash));
    };
    auto draw_line = [&](float o, float sw, ID2D1StrokeStyle* ss) {
      if (i == 0u) rt->DrawLine({x0, y0 + o}, {x1, y0 + o}, brush, sw, ss);
      else if (i == 1u) rt->DrawLine({x1 - o, y0}, {x1 - o, y1}, brush, sw, ss);
      else if (i == 2u) rt->DrawLine({x0, y1 - o}, {x1, y1 - o}, brush, sw, ss);
      else rt->DrawLine({x0 + o, y0}, {x0 + o, y1}, brush, sw, ss);
    };
    if (solid_like) {
      stroke_curved(0.0f, s.width, NV_BORDER_STYLE_SOLID, false);
    } else if (s.style == NV_BORDER_STYLE_DOUBLE) {
      const float band = s.width / 3.0f;
      if (curved) { stroke_curved(0.0f, band, NV_BORDER_STYLE_SOLID, false); stroke_curved(s.width - band, band, NV_BORDER_STYLE_SOLID, false); }
      else { draw_line(band * 0.5f, band, nullptr); draw_line(s.width - band * 0.5f, band, nullptr); }
    } else if (curved) {
      stroke_curved(0.0f, s.width, s.style, true);
    } else {
      const float edge_len = (i == 0u || i == 2u) ? r.width : r.height;
      draw_line(0.5f * s.width, s.width, cache.border_stroke(factory, s.style, s.width, edge_len, rb.has_dash, rb.dash));
    }
  }
}

void paint_focus_ring_d2d(ID2D1RenderTarget* rt, ID2D1Factory* factory, ID2D1SolidColorBrush* brush,
                          D2DPaintCache& cache, const WinNodeVisual& n, const Rect& r, float radius,
                          bool continuous) {
  if (!n.resolved_borders.has_visible_ring() || r.empty()) return;
  const host::ResolvedRing& rg = n.resolved_borders.ring;
  const float rw = rg.width, off = rg.offset_width > 0.0f ? rg.offset_width : 0.0f, sign = rg.inset ? -1.0f : 1.0f;
  const auto draw_band = [&](float expand, float width, uint32_t rgba) {
    if (!(width > 0.0f) || (rgba >> 24u) == 0u) return;
    if (n.has_border_shape()) {
      const float outer_inset = -(expand + width * 0.5f);
      const Rect clip_r = rg.inset ? r : r.inflate(std::max(0.0f, -outer_inset) + width + 1.0f);
      stroke_box_shape_band_d2d(rt, factory, brush, cache, r, clip_r, n.border_shape_bytes, outer_inset, width, rgba, NV_BORDER_STYLE_SOLID);
      return;
    }
    const Rect br{r.x - expand, r.y - expand, r.width + 2.0f * expand, r.height + 2.0f * expand};
    brush->SetColor(to_d2d(rgba));
    stroke_rect_or_rrect(rt, factory, brush, br, radius > 0.0f ? std::max(0.0f, radius + expand) : 0.0f, continuous, width);
  };
  if (off > 0.0f && (rg.offset_color >> 24u) != 0u) draw_band(sign * (off * 0.5f), off, rg.offset_color);
  draw_band(sign * (off + rw * 0.5f), rw, rg.color);
}

void paint_box_outline_d2d(ID2D1RenderTarget* rt, ID2D1Factory* factory, ID2D1SolidColorBrush* brush,
                           D2DPaintCache& cache, const WinNodeVisual& n, const Rect& r, bool continuous) {
  if (n.visual.outline_style == NV_BORDER_STYLE_NONE || !(n.visual.outline_width > 0.0f) ||
      (n.visual.outline_color >> 24u) == 0u || r.empty()) {
    return;
  }
  const float ow = n.visual.outline_width, off = std::isfinite(n.visual.outline_offset) ? n.visual.outline_offset : 0.0f;
  if (n.has_border_shape()) {
    stroke_box_shape_band_d2d(rt, factory, brush, cache, r, r.inflate(std::max(0.0f, off + ow) + ow + 1.0f),
                              n.border_shape_bytes, -(off + ow), ow, n.visual.outline_color, n.visual.outline_style);
    return;
  }
  const auto stroke_one = [&](float w, float o, uint8_t st) {
    const auto os = host::outline_stroke_shape(r.x, r.y, r.width, r.height, n.visual.border_radius, w, o);
    if (os.empty()) return;
    brush->SetColor(to_d2d(n.visual.outline_color));
    const float perim = host::rrect_perimeter(os.width, os.height, os.radius, continuous ? NV_CORNER_CURVE_CONTINUOUS : NV_CORNER_CURVE_CIRCULAR);
    stroke_rect_or_rrect(rt, factory, brush, Rect{os.x, os.y, os.width, os.height}, os.radius, continuous,
                         os.stroke_width, cache.border_stroke(factory, st, os.stroke_width, perim, false, {}));
  };
  if (n.visual.outline_style == NV_BORDER_STYLE_DOUBLE && ow >= host::kBorderDoubleMinWidth) {
    const float band = ow / 3.0f;
    stroke_one(band, off, NV_BORDER_STYLE_SOLID);
    stroke_one(band, off + ow - band, NV_BORDER_STYLE_SOLID);
  } else {
    stroke_one(ow, off, n.visual.outline_style);
  }
}

}  // namespace nv::win::d2d_internal
