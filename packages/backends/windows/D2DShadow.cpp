// Box shadows (CSS `box-shadow`) through Direct2D effects. Each shadow is a small effect graph
// over command lists of its rounded shapes (`host::box_shadow_shape`), built in the box's own
// coordinates and cached per node; a blurred one of bounded area also has Direct2D cache its
// rendered output (`D2D1_PROPERTY_CACHED`).
//   outer: Shadow(shape, sigma, color)                        DESTINATION_OUT box (never under the box)
//   inset: Flood(color) DESTINATION_OUT Shadow(hole, sigma)   DESTINATION_IN  padding box
// A blur of 0 skips the Shadow effect (the shape is recorded in its color, or is the hole as is).
#include <nv/windows/d2d_internal.hpp>

#include <d2d1effects.h>

#include <algorithm>

namespace nv::win {

using d2d_internal::to_d2d;
using Microsoft::WRL::ComPtr;

namespace {

/// Largest box (DIPs squared) whose blurred shadows Direct2D keeps rendered between frames: the
/// cached output is a texture of the box plus 6 sigma.
constexpr float kMaxCachedShadowArea = 1024.0f * 1024.0f;
constexpr uint32_t kOpaqueBlack = 0xFF000000u;

/// A command list of one (rounded) rect in `rgba`: an effect input (opaque: its alpha is the
/// shape's coverage). Null when it cannot be recorded.
ComPtr<ID2D1Image> shape_list(ID2D1DeviceContext* recorder, ID2D1SolidColorBrush* brush, const Rect& r, float radius,
                              uint32_t rgba) {
  ComPtr<ID2D1CommandList> list;
  if (FAILED(recorder->CreateCommandList(&list))) return nullptr;
  recorder->SetTarget(list.Get());
  recorder->BeginDraw();
  brush->SetColor(to_d2d(rgba));
  if (radius > 0.0f) {
    recorder->FillRoundedRectangle(D2D1::RoundedRect(to_d2d(r), radius, radius), brush);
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
ComPtr<ID2D1Image> composite(ID2D1DeviceContext* dc, ID2D1Image* destination, ID2D1Image* source,
                             D2D1_COMPOSITE_MODE mode, ComPtr<ID2D1Effect>* effect = nullptr) {
  ComPtr<ID2D1Effect> c = make_effect(dc, CLSID_D2D1Composite);
  if (!c || destination == nullptr || source == nullptr) return nullptr;
  c->SetInput(0, destination);
  c->SetInput(1, source);
  if (FAILED(c->SetValue(D2D1_COMPOSITE_PROP_MODE, mode))) return nullptr;
  if (effect != nullptr) *effect = c;
  return output(c.Get());
}

/// `shape`'s coverage blurred by the CSS Gaussian of `blur` (sigma = blur / 2) in `rgba` (the
/// Shadow effect's color is straight alpha).
ComPtr<ID2D1Image> blurred(ID2D1DeviceContext* dc, ID2D1Image* shape, float blur, uint32_t rgba) {
  ComPtr<ID2D1Effect> s = make_effect(dc, CLSID_D2D1Shadow);
  if (!s || shape == nullptr) return nullptr;
  s->SetInput(0, shape);
  const D2D1_COLOR_F c = to_d2d(rgba);
  if (FAILED(s->SetValue(D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION, blur * host::kBoxShadowSigmaPerBlur)) ||
      FAILED(s->SetValue(D2D1_SHADOW_PROP_COLOR, D2D1::Vector4F(c.r, c.g, c.b, c.a)))) {
    return nullptr;
  }
  return output(s.Get());
}

/// The graph of shadow `s` for a `width` x `height` box at the origin rounded by `radius`
/// (`box`: the box's shape); null when it cannot be built. `nothing` is set when the shadow paints
/// nothing at all (its shape is empty).
ComPtr<ID2D1Effect> shadow_graph(ID2D1DeviceContext* dc, ID2D1DeviceContext* recorder, ID2D1SolidColorBrush* brush,
                                 ID2D1Image* box, const host::BoxShadow& s, float width, float height, float radius,
                                 bool& nothing) {
  const host::BoxShadowShape sh = host::box_shadow_shape(s, width, height, radius);
  const Rect shape{sh.x, sh.y, sh.width, sh.height};
  const bool blur = s.blur_radius > 0.0f;
  ComPtr<ID2D1Effect> out;
  nothing = false;
  if (!s.inset) {
    nothing = sh.empty();  // the spread swallowed the shape
    if (nothing) return nullptr;
    const ComPtr<ID2D1Image> list = shape_list(recorder, brush, shape, sh.radius, blur ? kOpaqueBlack : s.color);
    const ComPtr<ID2D1Image> shadow = blur ? blurred(dc, list.Get(), s.blur_radius, s.color) : list;
    (void)composite(dc, shadow.Get(), box, D2D1_COMPOSITE_MODE_DESTINATION_OUT, &out);
  } else {
    const ComPtr<ID2D1Effect> flood = make_effect(dc, CLSID_D2D1Flood);
    const D2D1_COLOR_F c = to_d2d(s.color);  // Flood passes its color on as is: premultiplied
    if (!flood || FAILED(flood->SetValue(D2D1_FLOOD_PROP_COLOR, D2D1::Vector4F(c.r * c.a, c.g * c.a, c.b * c.a, c.a)))) {
      return nullptr;
    }
    ComPtr<ID2D1Image> ring = output(flood.Get());  // an empty hole: the whole box is shadow
    if (!sh.empty()) {
      const ComPtr<ID2D1Image> hole = shape_list(recorder, brush, shape, sh.radius, kOpaqueBlack);
      const ComPtr<ID2D1Image> soft = blur ? blurred(dc, hole.Get(), s.blur_radius, kOpaqueBlack) : hole;
      ring = composite(dc, ring.Get(), soft.Get(), D2D1_COMPOSITE_MODE_DESTINATION_OUT);
    }
    (void)composite(dc, ring.Get(), box, D2D1_COMPOSITE_MODE_DESTINATION_IN, &out);
  }
  if (out && blur && width * height <= kMaxCachedShadowArea) (void)out->SetValue(D2D1_PROPERTY_CACHED, TRUE);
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
  if (dc == nullptr || r.empty() || n.shadows.empty()) return;
  bind_target(rt);
  ShadowGraphs& c = inset ? shadows_[n.id].inset : shadows_[n.id].outer;
  if (c.width != r.width || c.height != r.height || c.radius != radius || c.shadows != n.shadows) {
    ID2D1DeviceContext* rec = recorder(dc);
    if (rec == nullptr) return;
    const ComPtr<ID2D1Image> box = shape_list(rec, recorder_brush_.Get(), Rect{0.0f, 0.0f, r.width, r.height}, radius,
                                              kOpaqueBlack);
    if (!box) return;
    ShadowGraphs built{r.width, r.height, radius, n.shadows, {}};
    for (const host::BoxShadow& s : n.shadows) {
      if (s.inset != inset || (s.color >> 24u) == 0u) continue;
      bool nothing = false;
      ComPtr<ID2D1Effect> g = shadow_graph(dc, rec, recorder_brush_.Get(), box.Get(), s, r.width, r.height, radius, nothing);
      if (!g && !nothing) return;  // not cached: retried on the next paint
      if (g) built.effects.push_back(std::move(g));
    }
    c = std::move(built);
  }
  for (auto it = c.effects.rbegin(); it != c.effects.rend(); ++it) {  // the first shadow paints on top
    dc->DrawImage(it->Get(), D2D1::Point2F(r.x, r.y));
  }
}

}  // namespace nv::win
