// Direct2D painting of the retained `NvWinVisualTree` (shadows, backgrounds, DirectWrite text,
// rounded clips, borders, opacity groups, registered `WinPaintComponent` plugins, and per-target
// `D2DPaintCache`). Values arrive sealed (`read_node`, `decode_box_shadows`): nothing here
// re-validates them.
#include <nv/windows/d2d_clip_guard.hpp>
#include <nv/windows/d2d_internal.hpp>

#include <nv/host/box_shape.hpp>

#include <algorithm>
#include <cmath>
#include <initializer_list>
#include <vector>

namespace nv::win {

using d2d_internal::build_box_shape_geometry;
using d2d_internal::to_d2d;

namespace {

float corner_radius(const WinNodeVisual& n, const Rect& r) noexcept {
  return std::min(n.visual.border_radius, 0.5f * std::min(r.width, r.height));
}

/// One pushed `ID2D1Layer` (opacity group, geometric clip, and/or opacity brush mask).
struct Layer {
  ID2D1Layer* layer = nullptr;
  ID2D1Geometry* mask = nullptr;
  ID2D1Brush* opacity_brush = nullptr;
  [[nodiscard]] bool pushed() const noexcept { return layer != nullptr; }
};

/// What `enter` pushed, handed back to `leave` (the walk keeps it on its own stack).
struct Pushed {
  Layer group;       // opacity
  Layer clip_path;   // CSS clip-path
  Layer clip;        // rounded/continuous overflow clip
  D2DGeometryClipGuard shape_clip;  // BoxShape overflow clip (`inner_geom`)
  Layer fade_y;      // scroll vertical fading-edge opacity brush
  Layer fade_x;      // scroll horizontal fading-edge opacity brush
  bool clip_path_empty = false;  // degenerate active clip-path (fail closed)
  bool axis_clip = false;
  explicit operator bool() const noexcept { return true; }  // always descend
};

/// Paints the visual tree in `NvWinVisualTree::walk` order; with a dirty rect, only nodes whose
/// painted area meets it draw (all are still traversed: children may overflow their parents).
class Painter {
 public:
  Painter(ID2D1RenderTarget* rt, ID2D1DeviceContext* dc, ID2D1Factory* factory, ID2D1SolidColorBrush* brush,
          const NvWinVisualTree& tree, const DirectWriteTextMeasurer& text, D2DPaintCache& cache,
          const Rect* dirty, bool offscreen, bool scrgb_linear) noexcept
      : rt_(rt), dc_(dc), factory_(factory), brush_(brush), tree_(tree), text_(text), cache_(cache),
        dirty_(dirty), offscreen_(offscreen), scrgb_linear_(scrgb_linear) {}
  ~Painter() noexcept { if (round_stroke_ != nullptr) round_stroke_->Release(); }

  Pushed enter(const WinNodeVisual& n, const PaintFrame& f) {
    Pushed p;
    const Rect& r = f.rect;
    if (n.visual.opacity < 0.999f) p.group = push_layer(nullptr, n.visual.opacity, nullptr);
    if (n.clip_path && n.clip_path->active() && !r.empty()) {
      if (ID2D1Geometry* cg = clip_shape_geometry(r, *n.clip_path)) {
        p.clip_path = push_layer(cg, 1.0f, &r);
      } else {
        rt_->PushAxisAlignedClip(D2D1::RectF(0.0f, 0.0f, 0.0f, 0.0f), D2D1_ANTIALIAS_MODE_ALIASED);
        p.clip_path_empty = true;
      }
    }
    const float radius = corner_radius(n, r);
    const bool has_shape = n.has_border_shape();
    const bool continuous = !has_shape && n.visual.corner_curve == NV_CORNER_CURVE_CONTINUOUS && radius > 0.0f;
    if (f.visible && !r.empty() && (dirty_ == nullptr || dirty_->intersects(r.inflate(n.shadow_reach)))) {
      cache_.paint_shadows(rt_, dc_, n, r, radius, false);
      paint_background(n, r, radius, continuous);
      cache_.paint_shadows(rt_, dc_, n, r, radius, true);
      // Content draws in the content box (inside border and padding), clipped to the box.
      const Rect content{r.x + n.content.x, r.y + n.content.y, n.content.width, n.content.height};
      const bool has_realizing = tree_.components().has_realizing_paint(n.primary_slot);
      const bool has_before_paint = (n.active_paint & tree_.components().paint_before_mask()).any();
      if (has_before_paint) {
        paint_before_components(n, r, content, radius, continuous);
      }
      if (!has_realizing && n.kind == host::NodeKind::Text) text(n, content);
    }
    if (n.clips() && !r.empty()) {
      if (has_shape) {
        const float bw = (n.visual.border_width > 0.0f && (n.visual.border_color >> 24u) != 0u)
                             ? std::min(n.visual.border_width, 0.5f * std::min(r.width, r.height))
                             : 0.0f;
        if (ID2D1PathGeometry* inner_geom = build_box_shape_geometry(factory_, r, n.border_shape_bytes, bw)) {
          p.shape_clip = D2DGeometryClipGuard(rt_, inner_geom, to_d2d(r), /*take_mask=*/true);
        } else {
          rt_->PushAxisAlignedClip(D2D1::RectF(0.0f, 0.0f, 0.0f, 0.0f), D2D1_ANTIALIAS_MODE_ALIASED);
          p.axis_clip = true;
        }
      } else if (radius > 0.0f) {
        p.clip = push_layer(box_geometry(r, radius, continuous), 1.0f, &r);
      } else {
        rt_->PushAxisAlignedClip(to_d2d(r), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        p.axis_clip = true;
      }
    }
    if (n.scrollable() && n.scroll.fading_edge_length > 0.0f && !r.empty()) {
      const auto [cw, ch] = tree_.content_size(n);
      const bool ax = n.has_scroll ? (n.scroll.axes == NV_SCROLL_AXES_HORIZONTAL || n.scroll.axes == NV_SCROLL_AXES_BOTH)
                                   : host::is_scrollable_overflow(n.visual.overflow_x);
      const bool ay = n.has_scroll ? (n.scroll.axes == NV_SCROLL_AXES_VERTICAL || n.scroll.axes == NV_SCROLL_AXES_BOTH)
                                   : (host::is_scrollable_overflow(n.visual.overflow_y) || n.kind == host::NodeKind::Scroll);
      const host::ScrollFadingStops stops = host::resolve_scroll_fading_stops(
          n.scroll_x, n.scroll_y, cw, ch, r.width, r.height, n.scroll.fading_edge_length, ax, ay);
      if (stops.y) p.fade_y = push_fade_layer(r, *stops.y, false);
      if (stops.x) p.fade_x = push_fade_layer(r, *stops.x, true);
    }
    return p;
  }

  void leave(const WinNodeVisual& n, const PaintFrame& f, Pushed& p) {
    pop_layer(p.fade_x);
    pop_layer(p.fade_y);
    if (p.axis_clip) rt_->PopAxisAlignedClip();
    p.shape_clip.reset();
    pop_layer(p.clip);
    const Rect& r = f.rect;
    if (f.visible && (dirty_ == nullptr || dirty_->intersects(r))) paint_scrollbar_thumbs(n, r);
    const float bw = n.visual.border_width;
    const bool has_shape = n.has_border_shape();
    const bool continuous = !has_shape && n.visual.corner_curve == NV_CORNER_CURVE_CONTINUOUS;
    if (f.visible && bw > 0.0f && (n.visual.border_color >> 24u) != 0u && (dirty_ == nullptr || dirty_->intersects(r))) {
      if (has_shape) {
        const float clamped_bw = std::min(bw, 0.5f * std::min(r.width, r.height));
        if (clamped_bw > 0.0f) stroke_box_shape_inner(r, r, n.border_shape_bytes, 0.0f, clamped_bw, n.visual.border_color);
      } else {
        const float half = 0.5f * bw;
        const Rect inset{r.x + half, r.y + half, r.width - bw, r.height - bw};
        if (!inset.empty()) {
          brush_->SetColor(to_d2d(n.visual.border_color));
          const float rr = std::max(0.0f, corner_radius(n, r) - half);
          if (rr > 0.0f && continuous) {
            if (ID2D1Geometry* g = box_geometry(inset, rr, true)) { rt_->DrawGeometry(g, brush_, bw); g->Release(); }
          } else if (rr > 0.0f) {
            rt_->DrawRoundedRectangle(D2D1::RoundedRect(to_d2d(inset), rr, rr), brush_, bw);
          } else {
            rt_->DrawRectangle(to_d2d(inset), brush_, bw);
          }
        }
      }
    }
    if (f.visible && (n.visual.outline_color >> 24u) != 0u &&
        (dirty_ == nullptr || dirty_->intersects(r.inflate(n.shadow_reach)))) {
      if (has_shape && n.visual.outline_width > 0.0f) {
        const float ow = n.visual.outline_width;
        const float off = std::isfinite(n.visual.outline_offset) ? n.visual.outline_offset : 0.0f;
        const Rect obounds = r.inflate(std::max(0.0f, off + ow) + ow + 1.0f);
        stroke_box_shape_inner(r, obounds, n.border_shape_bytes, -(off + ow), ow, n.visual.outline_color);
      } else if (!has_shape) {
        const auto os = host::outline_stroke_shape(r.x, r.y, r.width, r.height, n.visual.border_radius,
                                                   n.visual.outline_width, n.visual.outline_offset);
        if (!os.empty()) {
          brush_->SetColor(to_d2d(n.visual.outline_color));
          const Rect orect{os.x, os.y, os.width, os.height};
          if (os.radius > 0.0f && continuous) {
            if (ID2D1Geometry* g = box_geometry(orect, os.radius, true)) { rt_->DrawGeometry(g, brush_, os.stroke_width); g->Release(); }
          } else if (os.radius > 0.0f) {
            rt_->DrawRoundedRectangle(D2D1::RoundedRect(to_d2d(orect), os.radius, os.radius), brush_, os.stroke_width);
          } else {
            rt_->DrawRectangle(to_d2d(orect), brush_, os.stroke_width);
          }
        }
      }
    }
    if (f.visible && !r.empty() && (n.active_paint & tree_.components().paint_foreground_mask()).any() &&
        (dirty_ == nullptr || dirty_->intersects(r))) {
      const Rect content{r.x + n.content.x, r.y + n.content.y, n.content.width, n.content.height};
      if (!content.empty()) {
        if (has_shape) {
          if (ID2D1PathGeometry* g = build_box_shape_geometry(factory_, r, n.border_shape_bytes, 0.0f)) {
            D2DGeometryClipGuard fg_guard(rt_, g, to_d2d(r), /*take_mask=*/true);
            if (fg_guard.active()) paint_components_local(n, content, host::PaintLayer::Foreground);
          }
        } else {
          Layer fg_clip;
          bool fg_axis = false;
          if (push_clip(r, corner_radius(n, r), continuous, fg_clip, fg_axis)) {
            paint_components_local(n, content, host::PaintLayer::Foreground);
            pop_clip(fg_clip, fg_axis);
          }
        }
      }
    }
    if (p.clip_path_empty) rt_->PopAxisAlignedClip();
    pop_layer(p.clip_path);
    pop_layer(p.group);
  }

 private:
  ID2D1Geometry* rounded(const Rect& r, float radius) const {
    ID2D1RoundedRectangleGeometry* g = nullptr;
    if (factory_ == nullptr || FAILED(factory_->CreateRoundedRectangleGeometry(D2D1::RoundedRect(to_d2d(r), radius, radius), &g))) {
      return nullptr;
    }
    return g;
  }

  ID2D1Geometry* box_geometry(const Rect& r, float radius, bool continuous) const {
    if (!continuous || radius <= 0.0f) return rounded(r, radius);
    ID2D1PathGeometry* pg = nullptr;
    ID2D1GeometrySink* sink = nullptr;
    if (factory_ == nullptr || FAILED(factory_->CreatePathGeometry(&pg)) || FAILED(pg->Open(&sink))) {
      if (pg != nullptr) pg->Release();
      return rounded(r, radius);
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
    if (FAILED(hr)) { pg->Release(); return rounded(r, radius); }
    return pg;
  }

  ID2D1Geometry* clip_shape_geometry(const Rect& r, const host::ClipShape& s) const {
    if (factory_ == nullptr || r.empty()) return nullptr;
    switch (s.kind) {
      case host::ClipShape::Kind::Inset: {
        const auto ir = host::resolve_inset_rect(s, r.width, r.height);
        if (!ir) return nullptr;
        const Rect box{r.x + ir->x, r.y + ir->y, ir->w, ir->h};
        if (ir->radius > 0.0f) return rounded(box, ir->radius);
        ID2D1RectangleGeometry* g = nullptr;
        return SUCCEEDED(factory_->CreateRectangleGeometry(to_d2d(box), &g)) ? g : nullptr;
      }
      case host::ClipShape::Kind::Circle: {
        const float rad = host::resolve_circle_radius_px(s.c, r.width, r.height);
        ID2D1EllipseGeometry* g = nullptr;
        return rad > 0.0f && SUCCEEDED(factory_->CreateEllipseGeometry(
                                 D2D1::Ellipse(D2D1::Point2F(r.x + s.a * r.width, r.y + s.b * r.height), rad, rad), &g))
                   ? g : nullptr;
      }
      case host::ClipShape::Kind::Ellipse: {
        const float rx = std::max(0.0f, s.c * r.width), ry = std::max(0.0f, s.d * r.height);
        ID2D1EllipseGeometry* g = nullptr;
        return rx > 0.0f && ry > 0.0f &&
                       SUCCEEDED(factory_->CreateEllipseGeometry(
                           D2D1::Ellipse(D2D1::Point2F(r.x + s.a * r.width, r.y + s.b * r.height), rx, ry), &g))
                   ? g : nullptr;
      }
      case host::ClipShape::Kind::Polygon: {
        if (s.points.size() < 3u) return nullptr;
        ID2D1PathGeometry* pg = nullptr;
        ID2D1GeometrySink* sink = nullptr;
        if (FAILED(factory_->CreatePathGeometry(&pg)) || FAILED(pg->Open(&sink))) { if (pg) pg->Release(); return nullptr; }
        sink->SetFillMode(D2D1_FILL_MODE_ALTERNATE);
        sink->BeginFigure(D2D1::Point2F(r.x + s.points[0].first * r.width, r.y + s.points[0].second * r.height), D2D1_FIGURE_BEGIN_FILLED);
        for (size_t i = 1u; i < s.points.size(); ++i)
          sink->AddLine(D2D1::Point2F(r.x + s.points[i].first * r.width, r.y + s.points[i].second * r.height));
        sink->EndFigure(D2D1_FIGURE_END_CLOSED);
        const HRESULT hr = sink->Close(); sink->Release();
        if (FAILED(hr)) { pg->Release(); return nullptr; }
        return pg;
      }
      default: return nullptr;
    }
  }

  Layer push_fade_layer(const Rect& r, const host::FadingEdgeStops& st, bool horiz) {
    D2D1_GRADIENT_STOP gs[4];
    for (int k = 0; k < 4; ++k) gs[k] = D2D1::GradientStop(st.positions[k], D2D1::ColorF(0.0f, 0.0f, 0.0f, st.alphas[k]));
    ID2D1GradientStopCollection* col = nullptr;
    if (FAILED(rt_->CreateGradientStopCollection(gs, 4u, &col)) || col == nullptr) return Layer{};
    ID2D1LinearGradientBrush* grad = nullptr;
    const D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES props = D2D1::LinearGradientBrushProperties(
        D2D1::Point2F(r.x, r.y), horiz ? D2D1::Point2F(r.right(), r.y) : D2D1::Point2F(r.x, r.bottom()));
    const HRESULT hr = rt_->CreateLinearGradientBrush(props, col, &grad);
    col->Release();
    if (FAILED(hr) || grad == nullptr) return Layer{};
    return push_layer(nullptr, 1.0f, &r, grad);
  }

  /// Pushes a layer (takes `mask` and `opacity_brush`; `bounds` limits its surface, null = whole target).
  Layer push_layer(ID2D1Geometry* mask, float opacity, const Rect* bounds, ID2D1Brush* opacity_brush = nullptr) {
    Layer l;
    if (FAILED(rt_->CreateLayer(nullptr, &l.layer)) || l.layer == nullptr) {
      if (mask != nullptr) mask->Release();
      if (opacity_brush != nullptr) opacity_brush->Release();
      return Layer{};
    }
    l.mask = mask;
    l.opacity_brush = opacity_brush;
    rt_->PushLayer(D2D1::LayerParameters(bounds != nullptr ? to_d2d(*bounds) : D2D1::InfiniteRect(), mask,
                                         D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1::IdentityMatrix(), opacity, opacity_brush,
                                         D2D1_LAYER_OPTIONS_NONE),
                   l.layer);
    return l;
  }

  void pop_layer(Layer& l) {
    if (!l.pushed()) return;
    rt_->PopLayer();
    l.layer->Release();
    if (l.mask != nullptr) l.mask->Release();
    if (l.opacity_brush != nullptr) l.opacity_brush->Release();
    l = Layer{};
  }

  /// Clips to the node's rounded/continuous rect (or plain rect); `false` when a clip could not
  /// be built (nothing pushed: the caller must not draw unclipped).
  bool push_clip(const Rect& r, float radius, bool continuous, Layer& layer, bool& axis) {
    if (radius <= 0.0f) {
      rt_->PushAxisAlignedClip(to_d2d(r), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
      axis = true;
      return true;
    }
    ID2D1Geometry* mask = box_geometry(r, radius, continuous);
    if (mask == nullptr) return false;
    layer = push_layer(mask, 1.0f, &r);
    return layer.pushed();
  }

  void pop_clip(Layer& layer, bool axis) {
    if (axis) rt_->PopAxisAlignedClip();
    pop_layer(layer);
  }

  /// Overlay scrollbar thumbs over the (already clipped) scroll content.
  void paint_scrollbar_thumbs(const WinNodeVisual& n, const Rect& r) {
    const host::ScrollbarThumbs t = tree_.scrollbar_thumbs(n, r);
    if (!t.any()) return;
    const uint32_t rgba = host::scrollbar_thumb_rgba();
    for (const NvLayoutRect& thumb : {t.vertical, t.horizontal}) {
      if (host::ScrollbarThumbs::present(thumb)) fill(Rect::of(thumb), 0.5f * std::min(thumb.width, thumb.height), rgba, 1.0f);
    }
  }

  /// Fills `r` with `brush` along `shape` (a `border_shape`) when given, else rounded by `radius`.
  void fill_brush(const Rect& r, float radius, bool continuous, std::span<const uint8_t> shape, ID2D1Brush* brush) {
    if (!shape.empty()) {
      if (ID2D1PathGeometry* g = build_box_shape_geometry(factory_, r, shape, 0.0f)) {
        rt_->FillGeometry(g, brush);
        g->Release();
      }
    } else if (radius > 0.0f && continuous) {
      if (ID2D1Geometry* g = box_geometry(r, radius, true)) { rt_->FillGeometry(g, brush); g->Release(); }
    } else if (radius > 0.0f) {
      rt_->FillRoundedRectangle(D2D1::RoundedRect(to_d2d(r), radius, radius), brush);
    } else {
      rt_->FillRectangle(to_d2d(r), brush);
    }
  }

  void fill_color(const Rect& r, float radius, D2D1_COLOR_F color, bool continuous = false) {
    brush_->SetColor(color);
    fill_brush(r, radius, continuous, {}, brush_);
  }

  /// CSS `linear-gradient` / `radial-gradient` brush over the border box `r` (null when it cannot
  /// be created). Linear: the gradient line spans the box corners along `angle_deg` (0 = up).
  /// Radial: an ellipse with radii `radius * w/2`, `radius * h/2` around the normalized center.
  Microsoft::WRL::ComPtr<ID2D1Brush> gradient_brush(const host::BackgroundFill& f, const Rect& r) {
    if (f.stops.empty()) return nullptr;
    std::vector<D2D1_GRADIENT_STOP> stops;
    stops.reserve(f.stops.size());
    for (const auto& s : f.stops) stops.push_back(D2D1::GradientStop(std::clamp(s.offset, 0.0f, 1.0f), to_d2d(s.color)));
    Microsoft::WRL::ComPtr<ID2D1GradientStopCollection> collection;
    if (FAILED(rt_->CreateGradientStopCollection(stops.data(), static_cast<UINT32>(stops.size()), &collection))) {
      return nullptr;
    }
    Microsoft::WRL::ComPtr<ID2D1Brush> brush;
    if (f.kind == host::BackgroundFill::Kind::Radial) {
      const D2D1_POINT_2F center = D2D1::Point2F(r.x + f.center_x * r.width, r.y + f.center_y * r.height);
      Microsoft::WRL::ComPtr<ID2D1RadialGradientBrush> radial;
      if (SUCCEEDED(rt_->CreateRadialGradientBrush(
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
      if (SUCCEEDED(rt_->CreateLinearGradientBrush(
              D2D1::LinearGradientBrushProperties(D2D1::Point2F(cx - dx * half, cy - dy * half),
                                                  D2D1::Point2F(cx + dx * half, cy + dy * half)),
              collection.Get(), &linear))) {
        brush = linear;
      }
    }
    return brush;
  }

  /// The box's background (gradient, wide-gamut or sRGB solid) in its border shape or rounded rect.
  void paint_background(const WinNodeVisual& n, const Rect& r, float radius, bool continuous) {
    const std::span<const uint8_t> shape =
        n.has_border_shape() ? std::span<const uint8_t>(n.border_shape_bytes) : std::span<const uint8_t>{};
    if (n.background_gradient.has_value()) {
      if (const auto brush = gradient_brush(*n.background_gradient, r)) {
        fill_brush(r, radius, continuous, shape, brush.Get());
        return;
      }
    }
    if (n.background_wide_color.has_value()) {
      if (!n.background_wide_color->is_visible()) return;
      brush_->SetColor(d2d_internal::to_d2d_wide(*n.background_wide_color, scrgb_linear_));
    } else if ((n.visual.background >> 24u) != 0u) {
      brush_->SetColor(to_d2d(n.visual.background));
    } else {
      return;
    }
    fill_brush(r, radius, continuous, shape, brush_);
  }

  ID2D1StrokeStyle* round_join_stroke() noexcept {
    if (round_stroke_ != nullptr || factory_ == nullptr) return round_stroke_;
    const D2D1_STROKE_STYLE_PROPERTIES props = D2D1::StrokeStyleProperties(
        D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_LINE_JOIN_ROUND);
    if (FAILED(factory_->CreateStrokeStyle(props, nullptr, 0u, &round_stroke_))) round_stroke_ = nullptr;
    return round_stroke_;
  }

  void stroke_box_shape_inner(const Rect& box, const Rect& clip_bounds, std::span<const uint8_t> bytes, float inset_px,
                              float width, uint32_t rgba) {
    ID2D1PathGeometry* g = build_box_shape_geometry(factory_, box, bytes, inset_px);
    if (g == nullptr) return;
    {
      D2DGeometryClipGuard guard(rt_, g, to_d2d(clip_bounds));
      if (guard.active()) {
        brush_->SetColor(to_d2d(rgba));
        rt_->DrawGeometry(g, brush_, 2.0f * width, round_join_stroke());
      }
    }
    g->Release();
  }

  void fill(const Rect& r, float radius, uint32_t rgba, float alpha, bool continuous = false) {
    fill_color(r, radius, to_d2d(rgba, alpha), continuous);
  }

  /// Translates `rt_` to `content` origin and invokes `PaintComponent::paint` with node-local
  /// `{0, 0, content.width, content.height}`, matching the `component_registry.hpp` contract.
  void paint_components_local(const WinNodeVisual& n, const Rect& content, host::PaintLayer layer) {
    if (content.empty()) return;
    D2D1::Matrix3x2F prev = D2D1::Matrix3x2F::Identity();
    rt_->GetTransform(&prev);
    rt_->SetTransform(D2D1::Matrix3x2F::Translation(content.x, content.y) * prev);
    WinPaintContext ctx{rt_, dc_, factory_, brush_, &text_, !offscreen_ && n.native_view.hwnd != nullptr};
    (void)tree_.components().paint_node(ctx, n.id, n.primary_slot, n.active_paint, layer,
                                        NvLayoutRect{0.0f, 0.0f, content.width, content.height});
    rt_->SetTransform(prev);
  }

  /// BeforeBorders `PaintComponent` content placed in `content`, clipped to `r`.
  void paint_before_components(const WinNodeVisual& n, const Rect& r, const Rect& content, float radius,
                               bool continuous) {
    if (n.has_border_shape()) {
      if (ID2D1PathGeometry* g = build_box_shape_geometry(factory_, r, n.border_shape_bytes, 0.0f)) {
        D2DGeometryClipGuard guard(rt_, g, to_d2d(r), /*take_mask=*/true);
        if (guard.active()) paint_components_local(n, content, host::PaintLayer::BeforeBorders);
      }
      return;
    }
    Layer clip;
    bool axis = false;
    if (!push_clip(r, radius, continuous, clip, axis)) return;
    paint_components_local(n, content, host::PaintLayer::BeforeBorders);
    pop_clip(clip, axis);
  }

  void text(const WinNodeVisual& n, const Rect& r) {
    const std::string& shown = n.text;
    constexpr float alpha = 1.0f;
    const TextPaint& style = n.text_style;
    const std::span<const WinTextRun> runs(n.text_runs);
    if (shown.empty() || (runs.empty() && (style.color >> 24u) == 0u)) return;
    IDWriteTextLayout* layout = cache_.layout(text_, n.id, shown, style, r.width, r.height, runs);
    if (layout == nullptr) return;
    const D2D1_DRAW_TEXT_OPTIONS options =
        style.max_lines > 0u || n.clips() ? D2D1_DRAW_TEXT_OPTIONS_CLIP : D2D1_DRAW_TEXT_OPTIONS_NONE;
    if (!runs.empty()) {
      std::vector<DWRITE_HIT_TEST_METRICS> bg_metrics;
      bool bg_clipped = false;
      UINT32 u16_pos = 0u;
      for (const WinTextRun& run : runs) {
        if (static_cast<size_t>(run.text_off) + static_cast<size_t>(run.text_len) > shown.size()) continue;
        const UINT32 len = static_cast<UINT32>(host::utf8_to_wstring_lossy(std::string_view(shown).substr(run.text_off, run.text_len)).size());
        if (len > 0u) {
          const bool hidden = (run.flags & NV_TEXT_RUN_FLAG_HIDDEN) != 0u;
          if (!hidden && (run.background >> 24u) != 0u) {
            UINT32 metric_count = 0u;
            const HRESULT probe = layout->HitTestTextRange(u16_pos, len, r.x, r.y, nullptr, 0u, &metric_count);
            if ((probe == HRESULT_FROM_WIN32(ERROR_INSUFFICIENT_BUFFER) || SUCCEEDED(probe)) && metric_count > 0u) {
              bg_metrics.resize(metric_count);
              if (SUCCEEDED(layout->HitTestTextRange(u16_pos, len, r.x, r.y, bg_metrics.data(), metric_count,
                                                     &metric_count))) {
                if (!bg_clipped && options == D2D1_DRAW_TEXT_OPTIONS_CLIP) {
                  rt_->PushAxisAlignedClip(to_d2d(r), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                  bg_clipped = true;
                }
                brush_->SetColor(to_d2d(run.background, alpha));
                for (UINT32 m = 0u; m < metric_count; ++m) {
                  const DWRITE_HIT_TEST_METRICS& hm = bg_metrics[m];
                  if (hm.width > 0.0f && hm.height > 0.0f) {
                    rt_->FillRectangle(D2D1::RectF(hm.left, hm.top, hm.left + hm.width, hm.top + hm.height), brush_);
                  }
                }
              }
            }
          }
          if (ID2D1SolidColorBrush* rb = cache_.solid_brush(rt_, hidden ? 0u : run.color, alpha)) {
            (void)layout->SetDrawingEffect(rb, DWRITE_TEXT_RANGE{u16_pos, len});
          }
        }
        u16_pos += len;
      }
      if (bg_clipped) rt_->PopAxisAlignedClip();
    }
    brush_->SetColor(to_d2d(style.color, alpha));
    // A line clamp or a clipping box ends at the layout box: lines DirectWrite laid out past
    // its max height must not paint (`CLIP` clips to the layout box).
    rt_->DrawTextLayout(D2D1::Point2F(r.x, r.y), layout, brush_, options);
  }

  ID2D1RenderTarget* rt_;
  ID2D1DeviceContext* dc_;  // `rt_`'s Direct2D 1.1 face (effects); null before Windows 8
  ID2D1Factory* factory_;
  ID2D1SolidColorBrush* brush_;
  ID2D1StrokeStyle* round_stroke_ = nullptr;
  const NvWinVisualTree& tree_;
  const DirectWriteTextMeasurer& text_;
  D2DPaintCache& cache_;
  const Rect* dirty_;
  bool offscreen_;
  bool scrgb_linear_;
};

}  // namespace

HRESULT paint_visual_tree_d2d(ID2D1RenderTarget* rt, ID2D1Factory* factory, const NvWinVisualTree& tree,
                              const DirectWriteTextMeasurer& text, D2DPaintCache& cache, const Rect* dirty,
                              bool offscreen) {
  if (rt == nullptr) return E_INVALIDARG;
  ID2D1SolidColorBrush* brush = nullptr;
  HRESULT hr = rt->CreateSolidColorBrush(D2D1::ColorF(D2D1::ColorF::Black), &brush);
  if (FAILED(hr)) return hr;
  rt->BeginDraw();
  rt->SetTransform(D2D1::Matrix3x2F::Identity());
  if (dirty != nullptr) rt->PushAxisAlignedClip(to_d2d(*dirty), D2D1_ANTIALIAS_MODE_ALIASED);
  const bool scrgb_linear = rt->GetPixelFormat().format == DXGI_FORMAT_R16G16B16A16_FLOAT;
  const uint32_t bg = tree.root_background();
  const auto clear_sys_window = [rt]() {
    const COLORREF c = ::GetSysColor(COLOR_WINDOW);
    rt->Clear(D2D1::ColorF(GetRValue(c) / 255.0f, GetGValue(c) / 255.0f, GetBValue(c) / 255.0f, 1.0f));
  };
  if (tree.root_background_wide_color().has_value()) {
    if (tree.root_background_wide_color()->is_visible()) {
      rt->Clear(d2d_internal::to_d2d_wide(*tree.root_background_wide_color(), scrgb_linear));
    } else {
      clear_sys_window();
    }
  } else if ((bg >> 24u) != 0u) {
    rt->Clear(to_d2d(bg));  // (Clear honours the axis-aligned clip)
  } else {  // a transparent root shows the system window colour
    clear_sys_window();
  }
  Microsoft::WRL::ComPtr<ID2D1DeviceContext> dc;  // every render target is one since Windows 8
  (void)rt->QueryInterface(IID_PPV_ARGS(&dc));
  Painter painter(rt, dc.Get(), factory, brush, tree, text, cache, dirty, offscreen, scrgb_linear);
  tree.walk(painter);
  for (const NvOverlayItem& ov : tree.top_layer().overlays()) {
    if (const host::ScrimColor scrim = host::ScrimColor::of(ov); scrim.painted()) {
      brush->SetColor(to_d2d(scrim.rgba()));
      rt->FillRectangle(to_d2d(tree.root_rect()), brush);
    }
    tree.walk_overlay(ov, painter);
  }
  if (dirty != nullptr) rt->PopAxisAlignedClip();
  hr = rt->EndDraw();
  brush->Release();
  cache.prune(tree);
  return hr;
}

// --- D2DPaintCache ---------------------------------------------------------------------------

void D2DPaintCache::release() noexcept {
  for (auto& [key, br] : run_brushes_) {
    if (br != nullptr) br->Release();
  }
  run_brushes_.clear();
  for (auto& [id, l] : layouts_) l.layout->Release();
  layouts_.clear();
  shadows_.clear();
  recorder_brush_.Reset();
  recorder_.Reset();
  target_ = nullptr;
}

void D2DPaintCache::bind_target(ID2D1RenderTarget* rt) noexcept {
  if (rt == target_) return;  // target-owned resources belong to one render target
  for (auto& [key, br] : run_brushes_) {
    if (br != nullptr) br->Release();
  }
  run_brushes_.clear();
  shadows_.clear();  // effects and command lists belong to the target's device
  recorder_brush_.Reset();
  recorder_.Reset();
  target_ = rt;
}

IDWriteTextLayout* D2DPaintCache::layout(const DirectWriteTextMeasurer& m, uint32_t node, std::string_view text,
                                         const TextPaint& style, float width, float height,
                                         std::span<const WinTextRun> runs) {
  auto it = layouts_.find(node);
  if (it != layouts_.end() && it->second.width == width && it->second.height == height && it->second.text == text &&
      it->second.style == style && std::ranges::equal(it->second.runs, runs)) {
    return it->second.layout;
  }
  IDWriteTextLayout* fresh = m.create_layout(text, style, width, height);
  if (fresh != nullptr && !runs.empty()) m.apply_owned_runs(fresh, text, runs);
  if (it != layouts_.end()) {
    it->second.layout->Release();
    layouts_.erase(it);
  }
  if (fresh == nullptr) return nullptr;
  layouts_.emplace(node, Layout{fresh, std::string(text), style, std::vector<WinTextRun>(runs.begin(), runs.end()),
                                width, height});
  return fresh;
}

ID2D1SolidColorBrush* D2DPaintCache::solid_brush(ID2D1RenderTarget* rt, uint32_t rgba, float alpha) {
  if (rt == nullptr) return nullptr;
  bind_target(rt);
  const float clamped_alpha = std::clamp(alpha, 0.0f, 1.0f);
  const uint32_t scaled_a =
      static_cast<uint32_t>(std::lround(static_cast<float>((rgba >> 24u) & 0xFFu) * clamped_alpha)) & 0xFFu;
  const uint32_t key = (rgba & 0x00FFFFFFu) | (scaled_a << 24u);
  if (const auto it = run_brushes_.find(key); it != run_brushes_.end()) return it->second;
  if (run_brushes_.size() >= 256u) {
    for (auto& [k, br] : run_brushes_) {
      if (br != nullptr) br->Release();
    }
    run_brushes_.clear();
  }
  ID2D1SolidColorBrush* br = nullptr;
  if (FAILED(rt->CreateSolidColorBrush(d2d_internal::to_d2d(rgba, clamped_alpha), &br)) || br == nullptr) {
    return nullptr;
  }
  run_brushes_.emplace(key, br);
  return br;
}

void D2DPaintCache::prune(const NvWinVisualTree& tree) {
  for (auto it = layouts_.begin(); it != layouts_.end();) {
    if (tree.find(it->first) == nullptr) {
      it->second.layout->Release();
      it = layouts_.erase(it);
    } else {
      ++it;
    }
  }
  const auto gone = [&tree](const auto& entry) { return tree.find(entry.first) == nullptr; };
  std::erase_if(shadows_, gone);
}

}  // namespace nv::win
