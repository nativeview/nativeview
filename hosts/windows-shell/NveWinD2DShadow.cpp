// Box shadows (CSS `box-shadow`) through Direct2D effects. Each shadow is a small effect graph
// over command lists of its rounded shapes, built in the box's own coordinates and cached per node
// with Direct2D caching its rendered output: an unchanged shadow repaints as one cached image draw,
// a moved box only changes the draw offset.
//   outer: Shadow(shape, sigma, color)                        DESTINATION_OUT box (never under the box)
//   inset: Flood(color) DESTINATION_OUT Shadow(hole, sigma)   DESTINATION_IN  box (clipped to the box)
#include "NveWinD2DInternal.hpp"

#include <d2d1effects.h>

#include <algorithm>

namespace nve::win {

using d2d_internal::to_d2d;
using Microsoft::WRL::ComPtr;

namespace {

/// Direct2D's Gaussian standard deviation range ends at 250 DIPs.
constexpr float kMaxSigma = 250.0f;

/// Packed RGBA8888 as an effect color property (straight alpha).
D2D1_VECTOR_4F effect_color(uint32_t rgba) noexcept {
  const D2D1_COLOR_F c = to_d2d(rgba);
  return D2D1::Vector4F(c.r, c.g, c.b, c.a);
}

/// A command list of one opaque (rounded) rect: an effect input whose alpha is the shape's coverage.
ComPtr<ID2D1Image> shape_list(ID2D1DeviceContext* recorder, ID2D1SolidColorBrush* brush, const Rect& r, float radius) {
  ComPtr<ID2D1CommandList> list;
  if (r.empty() || FAILED(recorder->CreateCommandList(&list))) return nullptr;
  recorder->SetTarget(list.Get());
  recorder->BeginDraw();
  const float rr = std::clamp(radius, 0.0f, 0.5f * std::min(r.width, r.height));
  if (rr > 0.0f) {
    recorder->FillRoundedRectangle(D2D1::RoundedRect(to_d2d(r), rr, rr), brush);
  } else {
    recorder->FillRectangle(to_d2d(r), brush);
  }
  const HRESULT drawn = recorder->EndDraw();
  recorder->SetTarget(nullptr);
  if (FAILED(drawn) || FAILED(list->Close())) return nullptr;
  return list;
}

ComPtr<ID2D1Effect> make_effect(ID2D1DeviceContext* dc, REFCLSID id) {
  ComPtr<ID2D1Effect> e;
  if (FAILED(dc->CreateEffect(id, &e))) return nullptr;
  return e;
}

ComPtr<ID2D1Image> output(ID2D1Effect* e) {
  ComPtr<ID2D1Image> image;
  if (e != nullptr) e->GetOutput(&image);
  return image;
}

/// `source` composited onto `destination` in `mode` (Composite: input 0 is the destination).
ComPtr<ID2D1Effect> composite(ID2D1DeviceContext* dc, ID2D1Image* destination, ID2D1Image* source,
                              D2D1_COMPOSITE_MODE mode) {
  ComPtr<ID2D1Effect> c = make_effect(dc, CLSID_D2D1Composite);
  if (!c || destination == nullptr || source == nullptr) return nullptr;
  c->SetInput(0, destination);
  c->SetInput(1, source);
  if (FAILED(c->SetValue(D2D1_COMPOSITE_PROP_MODE, mode))) return nullptr;
  return c;
}

/// `shape`'s coverage blurred by the CSS Gaussian of `blur` (sigma = blur / 2), in `rgba`.
ComPtr<ID2D1Effect> blurred(ID2D1DeviceContext* dc, ID2D1Image* shape, float blur, uint32_t rgba) {
  ComPtr<ID2D1Effect> s = make_effect(dc, CLSID_D2D1Shadow);
  if (!s || shape == nullptr) return nullptr;
  s->SetInput(0, shape);
  const float sigma = std::min(blur * host::kBoxShadowSigmaPerBlur, kMaxSigma);
  if (FAILED(s->SetValue(D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION, sigma)) ||
      FAILED(s->SetValue(D2D1_SHADOW_PROP_COLOR, effect_color(rgba)))) {
    return nullptr;
  }
  return s;
}

/// The graph of shadow `s` of a `width` x `height` box at the origin rounded by `radius` (`body`:
/// the box's shape), its output cached by Direct2D; null when it paints nothing.
ComPtr<ID2D1Effect> shadow_graph(ID2D1DeviceContext* dc, ID2D1DeviceContext* recorder, ID2D1SolidColorBrush* brush,
                                 ID2D1Image* body, const host::BoxShadow& s, float width, float height, float radius) {
  const float spread = s.inset ? -s.spread_radius : s.spread_radius;
  const Rect shape{s.offset_x - spread, s.offset_y - spread, width + 2.0f * spread, height + 2.0f * spread};
  const float shape_radius = radius > 0.0f ? std::max(0.0f, radius + spread) : 0.0f;
  ComPtr<ID2D1Effect> out;
  if (!s.inset) {
    const ComPtr<ID2D1Image> list = shape_list(recorder, brush, shape, shape_radius);
    if (!list) return nullptr;  // spread swallowed the shape
    const ComPtr<ID2D1Effect> shadow = blurred(dc, list.Get(), s.blur_radius, s.color);
    out = composite(dc, output(shadow.Get()).Get(), body, D2D1_COMPOSITE_MODE_DESTINATION_OUT);
  } else {
    const ComPtr<ID2D1Effect> flood = make_effect(dc, CLSID_D2D1Flood);
    if (!flood || FAILED(flood->SetValue(D2D1_FLOOD_PROP_COLOR, effect_color(s.color)))) return nullptr;
    ComPtr<ID2D1Effect> ring = flood;  // no hole left: the whole box is shadow
    if (const ComPtr<ID2D1Image> hole = shape_list(recorder, brush, shape, shape_radius)) {
      const ComPtr<ID2D1Effect> hole_blur = blurred(dc, hole.Get(), s.blur_radius, 0xFF000000u);
      ring = composite(dc, output(flood.Get()).Get(), output(hole_blur.Get()).Get(), D2D1_COMPOSITE_MODE_DESTINATION_OUT);
    }
    out = composite(dc, output(ring.Get()).Get(), body, D2D1_COMPOSITE_MODE_DESTINATION_IN);
  }
  if (out) (void)out->SetValue(D2D1_PROPERTY_CACHED, TRUE);
  return out;
}

}  // namespace

ID2D1DeviceContext* D2DPaintCache::recorder(ID2D1DeviceContext* dc) {
  if (!recorder_) {
    ComPtr<ID2D1Device> device;
    dc->GetDevice(&device);
    if (!device || FAILED(device->CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE, &recorder_)) ||
        FAILED(recorder_->CreateSolidColorBrush(D2D1::ColorF(D2D1::ColorF::Black), &recorder_brush_))) {
      recorder_.Reset();
      return nullptr;
    }
  }
  return recorder_.Get();
}

void D2DPaintCache::paint_shadows(ID2D1RenderTarget* rt, ID2D1DeviceContext* dc, const WinNodeVisual& n, const Rect& r,
                                  float radius, bool inset) {
  if (dc == nullptr || n.shadows.empty()) return;
  bind_target(rt);
  NodeShadows& c = shadows_[n.id];
  if (c.width != r.width || c.height != r.height || c.radius != radius || c.shadows != n.shadows) {
    c = NodeShadows{r.width, r.height, radius, n.shadows, {}, {}};
    ID2D1DeviceContext* rec = recorder(dc);
    const ComPtr<ID2D1Image> body = rec != nullptr ? shape_list(rec, recorder_brush_.Get(), Rect{0.0f, 0.0f, r.width, r.height}, radius)
                                                   : nullptr;
    for (const host::BoxShadow& s : n.shadows) {
      if (!body || (s.color >> 24u) == 0u) continue;
      if (ComPtr<ID2D1Effect> g = shadow_graph(dc, rec, recorder_brush_.Get(), body.Get(), s, r.width, r.height, radius)) {
        (s.inset ? c.inset : c.outer).push_back(std::move(g));
      }
    }
  }
  const std::vector<ComPtr<ID2D1Effect>>& graphs = inset ? c.inset : c.outer;
  for (auto it = graphs.rbegin(); it != graphs.rend(); ++it) {  // the first shadow paints on top
    dc->DrawImage(it->Get(), D2D1::Point2F(r.x, r.y));
  }
}

}  // namespace nve::win
