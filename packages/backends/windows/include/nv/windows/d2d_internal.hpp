// Helpers shared by the Direct2D renderer, shadow cache, and host window.
#pragma once

#include <nv/host/box_shape.hpp>
#include <nv/windows/host_window.hpp>

#include <algorithm>
#include <cmath>
#include <span>
#include <vector>

namespace nv::win::d2d_internal {

[[nodiscard]] inline D2D1_RECT_F to_d2d(const Rect& r) noexcept { return D2D1::RectF(r.x, r.y, r.right(), r.bottom()); }

/// Packed RGBA8888 (`r | g<<8 | b<<16 | a<<24`) with its alpha scaled by `alpha`.
[[nodiscard]] inline D2D1_COLOR_F to_d2d(uint32_t rgba, float alpha = 1.0f) noexcept {
  const auto ch = [rgba](uint32_t shift) { return static_cast<float>((rgba >> shift) & 0xFFu) / 255.0f; };
  return D2D1::ColorF(ch(0u), ch(8u), ch(16u), ch(24u) * alpha);
}

/// Wide-gamut / HDR `WideColor` as a `D2D1_COLOR_F`: extended linear sRGB (`scRGB`) on
/// `DXGI_FORMAT_R16G16B16A16_FLOAT` targets (preserving HDR > 1.0 and Display P3 primaries),
/// else OKLab perceptually gamut-mapped sRGB on 8-bit UNORM targets.
[[nodiscard]] inline D2D1_COLOR_F to_d2d_wide(const host::WideColor& c, bool scrgb_linear = false,
                                              float alpha = 1.0f) noexcept {
  if (scrgb_linear) {
    const host::WideColor lin = host::wide_color_to_linear_srgb(c);
    return D2D1::ColorF(lin.r, lin.g, lin.b, lin.a * alpha);
  }
  const auto srgb = host::wide_color_to_srgb_gamut_mapped(c);
  return D2D1::ColorF(srgb[0], srgb[1], srgb[2], srgb[3] * alpha);
}

/// CSS `linear-gradient` / `radial-gradient` brush on `rt` over the border box `r` (null when it
/// cannot be created). Linear: the gradient line spans the box corners along `angle_deg` (0 = up).
/// Radial: an ellipse with radii `radius * w/2`, `radius * h/2` around the normalized center.
[[nodiscard]] inline Microsoft::WRL::ComPtr<ID2D1Brush> gradient_brush(ID2D1RenderTarget* rt,
                                                                      const host::BackgroundFill& f, const Rect& r) {
  if (rt == nullptr || f.stops.empty()) return nullptr;
  std::vector<D2D1_GRADIENT_STOP> stops;
  stops.reserve(f.stops.size());
  for (const auto& s : f.stops) stops.push_back(D2D1::GradientStop(std::clamp(s.offset, 0.0f, 1.0f), to_d2d(s.color)));
  Microsoft::WRL::ComPtr<ID2D1GradientStopCollection> collection;
  if (FAILED(rt->CreateGradientStopCollection(stops.data(), static_cast<UINT32>(stops.size()), &collection))) {
    return nullptr;
  }
  Microsoft::WRL::ComPtr<ID2D1Brush> brush;
  if (f.kind == host::BackgroundFill::Kind::Radial) {
    const D2D1_POINT_2F center = D2D1::Point2F(r.x + f.center_x * r.width, r.y + f.center_y * r.height);
    Microsoft::WRL::ComPtr<ID2D1RadialGradientBrush> radial;
    if (SUCCEEDED(rt->CreateRadialGradientBrush(
            D2D1::RadialGradientBrushProperties(center, D2D1::Point2F(0.0f, 0.0f), f.radius * 0.5f * r.width,
                                                f.radius * 0.5f * r.height),
            collection.Get(), &radial))) {
      brush = radial;
    }
  } else {
    constexpr float kDegToRad = 3.14159265358979323846f / 180.0f;
    const float dx = std::sin(f.angle_deg * kDegToRad), dy = -std::cos(f.angle_deg * kDegToRad);
    const float half = 0.5f * (std::fabs(r.width * dx) + std::fabs(r.height * dy));
    const float cx = r.x + 0.5f * r.width, cy = r.y + 0.5f * r.height;
    Microsoft::WRL::ComPtr<ID2D1LinearGradientBrush> linear;
    if (SUCCEEDED(rt->CreateLinearGradientBrush(
            D2D1::LinearGradientBrushProperties(D2D1::Point2F(cx - dx * half, cy - dy * half),
                                                D2D1::Point2F(cx + dx * half, cy + dy * half)),
            collection.Get(), &linear))) {
      brush = linear;
    }
  }
  return brush;
}

/// A text range (UTF-16) painted `shift` DIPs above its line (`NvTextRun::baseline_shift`,
/// positive raises) in `brush`.
struct ShiftedRange {
  UINT32 pos = 0u;
  UINT32 len = 0u;
  float shift = 0.0f;
  ID2D1Brush* brush = nullptr;
};

/// `DrawTextLayout` with `shifted` ranges moved vertically (paint only: DirectWrite has no
/// per-range baseline offset, and the layout's line boxes stay put). The layout first draws with
/// those ranges in `clear`, then once per range with everything else in `clear`, offset by its
/// shift, so DirectWrite still draws their glyphs and decorations. Leaves the layout's drawing
/// effects changed: callers re-set them before each paint.
inline void draw_text_layout(ID2D1RenderTarget* rt, IDWriteTextLayout* layout, D2D1_POINT_2F at, ID2D1Brush* fill,
                             D2D1_DRAW_TEXT_OPTIONS options, std::span<const ShiftedRange> shifted, ID2D1Brush* clear) {
  if (shifted.empty() || clear == nullptr) {
    rt->DrawTextLayout(at, layout, fill, options);
    return;
  }
  for (const ShiftedRange& s : shifted) (void)layout->SetDrawingEffect(clear, DWRITE_TEXT_RANGE{s.pos, s.len});
  rt->DrawTextLayout(at, layout, fill, options);
  for (const ShiftedRange& s : shifted) {
    (void)layout->SetDrawingEffect(clear, DWRITE_TEXT_RANGE{0u, UINT32_MAX});
    (void)layout->SetDrawingEffect(s.brush != nullptr ? s.brush : fill, DWRITE_TEXT_RANGE{s.pos, s.len});
    rt->DrawTextLayout(D2D1::Point2F(at.x, at.y - s.shift), layout, fill, options);
  }
}

/// `r` with continuous (squircle) corners of `radius` (`host::emit_continuous_rrect`, the curve of
/// `NV_CORNER_CURVE_CONTINUOUS`). Caller owns the result; null on failure.
[[nodiscard]] inline ID2D1PathGeometry* build_continuous_rrect_geometry(ID2D1Factory* factory, const Rect& r,
                                                                        float radius) {
  ID2D1PathGeometry* pg = nullptr;
  ID2D1GeometrySink* sink = nullptr;
  if (factory == nullptr || FAILED(factory->CreatePathGeometry(&pg)) || FAILED(pg->Open(&sink))) {
    if (pg != nullptr) pg->Release();
    return nullptr;
  }
  host::emit_continuous_rrect(
      r.x, r.y, r.width, r.height, radius,
      [&](float x, float y) { sink->BeginFigure(D2D1::Point2F(x, y), D2D1_FIGURE_BEGIN_FILLED); },
      [&](float x, float y) { sink->AddLine(D2D1::Point2F(x, y)); },
      [&](float c1x, float c1y, float c2x, float c2y, float x, float y) {
        sink->AddBezier(D2D1::BezierSegment(D2D1::Point2F(c1x, c1y), D2D1::Point2F(c2x, c2y), D2D1::Point2F(x, y)));
      },
      [&]() { sink->EndFigure(D2D1_FIGURE_END_CLOSED); });
  const HRESULT hr = sink->Close();
  sink->Release();
  if (FAILED(hr)) {
    pg->Release();
    return nullptr;
  }
  return pg;
}

/// Builds an `ID2D1PathGeometry` from flat `nv.res.box_shape` bytes anchored at `r` with
/// concentric `inset_px` (`> 0` shrinks inward, `< 0` expands outward). Caller owns the returned
/// COM pointer (`Release()`). Returns `nullptr` on empty, invalid, or collapsed shapes.
[[nodiscard]] inline ID2D1PathGeometry* build_box_shape_geometry(ID2D1Factory* factory, const Rect& r,
                                                                 std::span<const uint8_t> bytes,
                                                                 float inset_px = 0.0f) {
  if (factory == nullptr || r.empty() || !host::box_shape_active(bytes)) return nullptr;
  ID2D1PathGeometry* pg = nullptr;
  ID2D1GeometrySink* sink = nullptr;
  if (FAILED(factory->CreatePathGeometry(&pg)) || FAILED(pg->Open(&sink))) {
    if (pg != nullptr) pg->Release();
    return nullptr;
  }
  sink->SetFillMode(D2D1_FILL_MODE_ALTERNATE);
  bool in_figure = false;
  uint32_t verbs = 0u;
  const bool ok =
      host::resolve_box_shape(bytes, r.x, r.y, r.width, r.height, inset_px, [&](uint8_t verb, const float* c) {
        switch (verb) {
          case NV_PATH_VERB_MOVE_TO:
            if (in_figure) sink->EndFigure(D2D1_FIGURE_END_OPEN);
            sink->BeginFigure(D2D1::Point2F(c[0], c[1]), D2D1_FIGURE_BEGIN_FILLED);
            in_figure = true;
            ++verbs;
            break;
          case NV_PATH_VERB_LINE_TO:
            if (in_figure) { sink->AddLine(D2D1::Point2F(c[0], c[1])); ++verbs; }
            break;
          case NV_PATH_VERB_CUBIC_TO:
            if (in_figure) {
              sink->AddBezier(D2D1::BezierSegment(D2D1::Point2F(c[0], c[1]), D2D1::Point2F(c[2], c[3]),
                                                  D2D1::Point2F(c[4], c[5])));
              ++verbs;
            }
            break;
          case NV_PATH_VERB_CLOSE:
            if (in_figure) { sink->EndFigure(D2D1_FIGURE_END_CLOSED); in_figure = false; }
            break;
          default: break;
        }
      });
  if (in_figure) sink->EndFigure(D2D1_FIGURE_END_CLOSED);
  const HRESULT hr = sink->Close();
  sink->Release();
  if (!ok || verbs == 0u || FAILED(hr)) { pg->Release(); return nullptr; }
  return pg;
}

}  // namespace nv::win::d2d_internal
