// `nv.svg` Windows `PaintComponent` plugin: portable snapshot preparation + Direct2D path
// geometry recording (`ID2D1PathGeometry`, `AddQuadraticBezier`, `D2D1_FILL_MODE_ALTERNATE`)
// under `#if defined(_WIN32)`.
#include <nv/svg/paint_state.hpp>
#include <nv/svg/windows/paint_component.hpp>

#include <algorithm>
#include <cmath>

namespace nv::svg_windows {

#if defined(_WIN32)
namespace {

using Microsoft::WRL::ComPtr;

/// `nv::svg::record_picture` backend: one `ID2D1PathGeometry` per shape in `viewBox` space.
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
          sink->AddQuadraticBezier(
              D2D1::QuadraticBezierSegment(D2D1::Point2F(s.v[0], s.v[1]), D2D1::Point2F(s.v[2], s.v[3])));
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

  void paint(const svg::ShapePaint& p) {
    if (ComPtr<ID2D1PathGeometry> geo = geometry(p.even_odd)) shapes.push_back({std::move(geo), p});
    reset();
  }
};

D2D1::ColorF to_color(svg::SvgColor c) { return D2D1::ColorF(c.r / 255.0f, c.g / 255.0f, c.b / 255.0f, c.a / 255.0f); }

}  // namespace

void D2DSvgCache::clear() noexcept {
  svgs_.clear();
  for (auto& s : stroke_styles_) s.Reset();
  factory_ = nullptr;
}

void D2DSvgCache::bind_factory(ID2D1Factory* factory) noexcept {
  if (factory == factory_) return;
  svgs_.clear();
  for (auto& s : stroke_styles_) s.Reset();
  factory_ = factory;
}

ID2D1StrokeStyle* D2DSvgCache::stroke_style(ID2D1Factory* factory, nv::svg::StrokeCap cap, nv::svg::StrokeJoin join) {
  bind_factory(factory);
  const size_t idx = static_cast<size_t>(cap) * 3u + static_cast<size_t>(join);
  if (idx >= stroke_styles_.size()) return nullptr;
  if (stroke_styles_[idx] == nullptr && factory != nullptr) {
    const D2D1_CAP_STYLE d2d_cap = cap == nv::svg::StrokeCap::Butt
                                       ? D2D1_CAP_STYLE_FLAT
                                       : (cap == nv::svg::StrokeCap::Square ? D2D1_CAP_STYLE_SQUARE : D2D1_CAP_STYLE_ROUND);
    const D2D1_LINE_JOIN d2d_join = join == nv::svg::StrokeJoin::Miter
                                        ? D2D1_LINE_JOIN_MITER
                                        : (join == nv::svg::StrokeJoin::Bevel ? D2D1_LINE_JOIN_BEVEL : D2D1_LINE_JOIN_ROUND);
    const D2D1_STROKE_STYLE_PROPERTIES props =
        D2D1::StrokeStyleProperties(d2d_cap, d2d_cap, d2d_cap, d2d_join);
    (void)factory->CreateStrokeStyle(&props, nullptr, 0u, &stroke_styles_[idx]);
  }
  return stroke_styles_[idx].Get();
}

const SvgGeometry* D2DSvgCache::svg(ID2D1Factory* factory, uint32_t node, std::span<const uint8_t> bytes) {
  if (factory == nullptr) return nullptr;
  bind_factory(factory);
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

bool render_svg_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, ID2D1Factory* factory,
                       D2DSvgCache& cache, uint32_t node, const D2D1_RECT_F& bounds,
                       std::span<const uint8_t> bytes, std::optional<uint32_t> tint,
                       bool mirror_horizontal) noexcept {
  if (rt == nullptr || brush == nullptr || factory == nullptr || !std::isfinite(bounds.left) ||
      !std::isfinite(bounds.top)) {
    return false;
  }
  const SvgGeometry* picture = nullptr;
  try {
    picture = cache.svg(factory, node, bytes);
  } catch (...) {
    return false;
  }
  if (picture == nullptr) return false;
  const std::optional<svg::Transform> t =
      svg::view_box_transform(picture->header, bounds.right - bounds.left, bounds.bottom - bounds.top,
                              mirror_horizontal);
  if (!t) return false;
  D2D1::Matrix3x2F prev = D2D1::Matrix3x2F::Identity();
  rt->GetTransform(&prev);
  rt->PushAxisAlignedClip(bounds, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
  rt->SetTransform(D2D1::Matrix3x2F::Scale(t->mirror ? -t->scale : t->scale, t->scale) *
                   D2D1::Matrix3x2F::Translation(t->tx, t->ty) *
                   D2D1::Matrix3x2F::Translation(bounds.left, bounds.top) * prev);
  for (const SvgShape& shape : picture->shapes) {
    const svg::ShapePaint paint = svg::tinted(shape.paint, tint);
    if (paint.fill) {
      brush->SetColor(to_color(*paint.fill));
      rt->FillGeometry(shape.geometry.Get(), brush);
    }
    if (paint.stroke) {
      ID2D1StrokeStyle* style = cache.stroke_style(factory, paint.stroke_cap, paint.stroke_join);
      brush->SetColor(to_color(*paint.stroke));
      rt->DrawGeometry(shape.geometry.Get(), brush, paint.stroke_width, style);
    }
  }
  rt->SetTransform(prev);
  rt->PopAxisAlignedClip();
  return true;
}
#endif

namespace {

class WinSvgPaintComponent final : public nv::win::WinPaintComponent {
 public:
  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_SVG_DESC.key; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full) override {
#if defined(_WIN32)
    const auto drop_cb = [](void* ctx, uint32_t nid) noexcept { static_cast<D2DSvgCache*>(ctx)->erase(nid); };
    state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                         invalidator, full, drop_cb, &cache_);
#else
    state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                         invalidator, full);
#endif
  }

  bool paint(nv::win::WinPaintContext& ctx, uint32_t node_id, const NvLayoutRect& content_rect) override {
#if defined(_WIN32)
    const svg::SvgPaintState::Entry* e = state_.find(node_id);
    if (e == nullptr || e->bytes.empty()) return false;
    const D2D1_RECT_F bounds =
        D2D1::RectF(content_rect.x, content_rect.y, content_rect.x + content_rect.width,
                    content_rect.y + content_rect.height);
    return render_svg_to_d2d(ctx.rt, ctx.brush, ctx.factory, cache_, node_id, bounds, e->bytes, e->tint, e->mirror);
#else
    (void)ctx;
    (void)node_id;
    (void)content_rect;
    return false;
#endif
  }

  void clear() noexcept override {
    state_.clear();
#if defined(_WIN32)
    cache_.clear();
#endif
  }

  void prune_resources() noexcept override {
#if defined(_WIN32)
    cache_.clear();
#endif
  }

 private:
  svg::SvgPaintState state_;
#if defined(_WIN32)
  D2DSvgCache cache_;
#endif
};

}  // namespace

std::unique_ptr<nv::win::WinPaintComponent> make_svg_paint_component() {
  return std::make_unique<WinSvgPaintComponent>();
}

}  // namespace nv::svg_windows
