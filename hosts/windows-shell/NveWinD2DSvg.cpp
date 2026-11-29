// `nve.svg` on Windows: flat `nve.res.svg_picture` replayed onto Direct2D path geometries.
#include "NveWinHostWindow.hpp"

#include <nve/svg/svg.hpp>

#include <wrl/client.h>

#include <cmath>
#include <optional>
#include <vector>

namespace nve::win {

namespace {

using Microsoft::WRL::ComPtr;

/// `nve::svg::draw_picture` backend: one `ID2D1PathGeometry` per shape in `viewBox` space under
/// the render target's transform. Figures are filled (`D2D1_FIGURE_BEGIN_FILLED`) and the fill
/// mode is fixed when the shape is painted, so the sink is recorded first and opened per shape.
struct D2DPathBackend {
  ID2D1RenderTarget* rt;
  ID2D1SolidColorBrush* brush;
  ID2D1Factory* factory;
  ID2D1StrokeStyle* round;
  D2D1::Matrix3x2F base;

  struct Segment {
    uint8_t op;  // 0 move, 1 line, 2 quad, 3 cubic, 4 close
    float v[6];
  };
  std::vector<Segment> path;

  void transform(const svg::Transform& t) {
    rt->SetTransform(D2D1::Matrix3x2F::Scale(t.scale, t.scale) * D2D1::Matrix3x2F::Translation(t.tx, t.ty) * base);
  }
  void move_to(float x, float y) { path.push_back({0u, {x, y}}); }
  void line_to(float x, float y) { path.push_back({1u, {x, y}}); }
  void quad_to(float cx, float cy, float x, float y) { path.push_back({2u, {cx, cy, x, y}}); }
  void cubic_to(float a, float b, float c, float d, float x, float y) { path.push_back({3u, {a, b, c, d, x, y}}); }
  void close() { path.push_back({4u, {}}); }
  void reset() { path.clear(); }

  ComPtr<ID2D1PathGeometry> geometry(bool even_odd) const {
    ComPtr<ID2D1PathGeometry> geo;
    ComPtr<ID2D1GeometrySink> sink;
    if (FAILED(factory->CreatePathGeometry(&geo)) || FAILED(geo->Open(&sink))) return nullptr;
    sink->SetFillMode(even_odd ? D2D1_FILL_MODE_ALTERNATE : D2D1_FILL_MODE_WINDING);
    bool open = false;
    for (const Segment& s : path) {
      switch (s.op) {
        case 0u:
          if (open) sink->EndFigure(D2D1_FIGURE_END_OPEN);
          sink->BeginFigure(D2D1::Point2F(s.v[0], s.v[1]), D2D1_FIGURE_BEGIN_FILLED);
          open = true;
          break;
        case 1u: sink->AddLine(D2D1::Point2F(s.v[0], s.v[1])); break;
        case 2u:
          sink->AddQuadraticBezier(D2D1::QuadraticBezierSegment(D2D1::Point2F(s.v[0], s.v[1]), D2D1::Point2F(s.v[2], s.v[3])));
          break;
        case 3u:
          sink->AddBezier(D2D1::BezierSegment(D2D1::Point2F(s.v[0], s.v[1]), D2D1::Point2F(s.v[2], s.v[3]),
                                              D2D1::Point2F(s.v[4], s.v[5])));
          break;
        default:
          sink->EndFigure(D2D1_FIGURE_END_CLOSED);
          open = false;
          break;
      }
    }
    if (open) sink->EndFigure(D2D1_FIGURE_END_OPEN);
    return SUCCEEDED(sink->Close()) ? geo : nullptr;
  }

  void color(svg::SvgColor c) const { brush->SetColor(D2D1::ColorF(c.r / 255.0f, c.g / 255.0f, c.b / 255.0f, c.a / 255.0f)); }

  void paint(const svg::Paint& p) {
    if (const ComPtr<ID2D1PathGeometry> geo = geometry(p.even_odd)) {
      if (p.fill) {
        color(*p.fill);
        rt->FillGeometry(geo.Get(), brush);
      }
      if (p.stroke) {
        color(*p.stroke);
        rt->DrawGeometry(geo.Get(), brush, p.stroke_width, round);
      }
    }
    reset();
  }
};

}  // namespace

bool render_svg_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, ID2D1Factory* factory,
                       const D2D1_RECT_F& bounds, std::span<const uint8_t> bytes, std::optional<uint32_t> tint) noexcept {
  if (rt == nullptr || brush == nullptr || factory == nullptr || !std::isfinite(bounds.left) ||
      !std::isfinite(bounds.top)) {
    return false;
  }
  ComPtr<ID2D1StrokeStyle> round;
  const D2D1_STROKE_STYLE_PROPERTIES props =
      D2D1::StrokeStyleProperties(D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_LINE_JOIN_ROUND);
  (void)factory->CreateStrokeStyle(&props, nullptr, 0u, &round);
  D2D1::Matrix3x2F prev = D2D1::Matrix3x2F::Identity();
  rt->GetTransform(&prev);
  rt->PushAxisAlignedClip(bounds, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
  D2DPathBackend backend{rt, brush, factory, round.Get(), D2D1::Matrix3x2F::Translation(bounds.left, bounds.top) * prev, {}};
  bool drawn = false;
  try {
    drawn = svg::draw_picture(bytes, bounds.right - bounds.left, bounds.bottom - bounds.top, tint, backend);
  } catch (...) {  // allocation failure while recording a shape: leave the frame consistent
    drawn = false;
  }
  rt->PopAxisAlignedClip();
  rt->SetTransform(prev);
  return drawn;
}

}  // namespace nve::win
