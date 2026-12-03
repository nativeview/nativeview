// `nve.svg` on Windows: flat `nve.res.svg_picture` recorded once per node into Direct2D path
// geometries (`D2DPaintCache::svg`) and painted under the node's `viewBox` transform.
#include "NveWinHostWindow.hpp"

#include <wrl/client.h>

#include <cmath>
#include <optional>
#include <vector>

namespace nve::win {

namespace {

using Microsoft::WRL::ComPtr;

/// `nve::svg::record_picture` backend: one `ID2D1PathGeometry` per shape in `viewBox` space.
/// `SetFillMode` must precede the first `BeginFigure`, and the fill rule is only known when the
/// shape is painted, so segments are recorded first and the sink is opened per shape.
struct D2DGeometryRecorder {
  ID2D1Factory* factory;
  std::vector<SvgShape>& shapes;

  struct Segment {
    uint8_t op;  // 0 move, 1 line, 2 quad, 3 cubic, 4 close
    float v[6];
  };
  std::vector<Segment> path;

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

  void paint(const svg::Paint& p) {
    if (ComPtr<ID2D1PathGeometry> geo = geometry(p.even_odd)) shapes.push_back({std::move(geo), p});
    reset();
  }
};

D2D1::ColorF to_color(svg::SvgColor c) { return D2D1::ColorF(c.r / 255.0f, c.g / 255.0f, c.b / 255.0f, c.a / 255.0f); }

}  // namespace

// --- D2DPaintCache: svg -----------------------------------------------------------------------

void D2DPaintCache::bind_factory(ID2D1Factory* factory) noexcept {
  if (factory == svg_factory_) return;  // geometry and stroke styles belong to one factory
  svgs_.clear();
  round_stroke_.Reset();
  svg_factory_ = factory;
}

ID2D1StrokeStyle* D2DPaintCache::round_stroke(ID2D1Factory* factory) {
  bind_factory(factory);
  if (round_stroke_ == nullptr && factory != nullptr) {
    const D2D1_STROKE_STYLE_PROPERTIES props = D2D1::StrokeStyleProperties(
        D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_LINE_JOIN_ROUND);
    (void)factory->CreateStrokeStyle(&props, nullptr, 0u, &round_stroke_);
  }
  return round_stroke_.Get();
}

const SvgGeometry* D2DPaintCache::svg(ID2D1Factory* factory, uint32_t node, std::span<const uint8_t> bytes) {
  if (factory == nullptr) return nullptr;
  bind_factory(factory);
  // A cache hit reads only the header: `content_hash` covers every word after it.
  svg::picture::Header head{};
  if (svg::picture::decode_header(bytes, head) != svg::picture::Error::Ok) {
    svgs_.erase(node);
    return nullptr;
  }
  const uint64_t hash = (uint64_t{head.content_hash_hi} << 32u) | head.content_hash_lo;
  if (const auto it = svgs_.find(node); it != svgs_.end() && it->second.content_hash == hash) return &it->second;
  SvgGeometry built{hash, {}, {}};
  D2DGeometryRecorder recorder{factory, built.shapes, {}};
  const std::optional<svg::picture::Header> header = svg::record_picture(bytes, std::nullopt, recorder);
  if (!header) {
    svgs_.erase(node);
    return nullptr;
  }
  built.header = *header;
  return &(svgs_[node] = std::move(built));
}

bool render_svg_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, ID2D1Factory* factory, D2DPaintCache& cache,
                       uint32_t node, const D2D1_RECT_F& bounds, std::span<const uint8_t> bytes,
                       std::optional<uint32_t> tint) noexcept {
  if (rt == nullptr || brush == nullptr || factory == nullptr || !std::isfinite(bounds.left) ||
      !std::isfinite(bounds.top)) {
    return false;
  }
  const SvgGeometry* picture = nullptr;
  ID2D1StrokeStyle* round = nullptr;
  try {
    picture = cache.svg(factory, node, bytes);
    round = cache.round_stroke(factory);
  } catch (...) {  // allocation failure while recording: paint nothing this frame
    return false;
  }
  if (picture == nullptr) return false;
  const std::optional<svg::Transform> t =
      svg::view_box_transform(picture->header, bounds.right - bounds.left, bounds.bottom - bounds.top);
  if (!t) return false;
  D2D1::Matrix3x2F prev = D2D1::Matrix3x2F::Identity();
  rt->GetTransform(&prev);
  rt->PushAxisAlignedClip(bounds, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
  rt->SetTransform(D2D1::Matrix3x2F::Scale(t->scale, t->scale) * D2D1::Matrix3x2F::Translation(t->tx, t->ty) *
                   D2D1::Matrix3x2F::Translation(bounds.left, bounds.top) * prev);
  for (const SvgShape& shape : picture->shapes) {
    const svg::Paint paint = svg::tinted(shape.paint, tint);
    if (paint.fill) {
      brush->SetColor(to_color(*paint.fill));
      rt->FillGeometry(shape.geometry.Get(), brush);
    }
    if (paint.stroke) {
      brush->SetColor(to_color(*paint.stroke));
      rt->DrawGeometry(shape.geometry.Get(), brush, paint.stroke_width, round);
    }
  }
  rt->SetTransform(prev);
  rt->PopAxisAlignedClip();
  return true;
}

}  // namespace nve::win
