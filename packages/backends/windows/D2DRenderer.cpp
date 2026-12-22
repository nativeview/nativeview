// Direct2D painting of the retained `NvWinVisualTree` (shadows, backgrounds, DirectWrite text,
// rounded clips, borders, opacity groups, filters, registered `WinPaintComponent` plugins, and
// per-target `D2DPaintCache`). Values arrive sealed (`read_node`, `decode_box_shadows`): nothing
// here re-validates them.
//
// Filters: a `filter` node records itself and its subtree into a command list in its untransformed
// space (a blur scales with its transform, as in CSS) that its cached effect graph draws back. A
// `backdrop_filter` replays the scene painted before the node (the walk halted at it; unlike a
// target read-back this sees content inside ancestors' layers and recordings), crops it to the
// box, filters it and draws it clipped to the node's shape before the node's own paint.
#include <nv/windows/d2d_clip_guard.hpp>
#include <nv/windows/d2d_internal.hpp>

#include <nv/host/box_shape.hpp>

#include <algorithm>
#include <cmath>
#include <initializer_list>
#include <vector>

namespace nv::win {

using d2d_internal::build_box_shape_geometry;
using d2d_internal::draw_text_layout;
using d2d_internal::ShiftedRange;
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
  Layer mask_layer;  // fast-path Linear/Radial `Visual::mask_image` opacity brush
  Layer clip;        // rounded/continuous overflow clip
  D2DGeometryClipGuard shape_clip;  // BoxShape overflow clip (`inner_geom`)
  Layer fade_y;      // scroll vertical fading-edge opacity brush
  Layer fade_x;      // scroll horizontal fading-edge opacity brush
  bool clip_path_empty = false;  // degenerate active clip-path (fail closed)
  bool axis_clip = false;
  bool transformed = false;  // `enter` set the frame's `nv.transform`; `leave` restores `prev`
  bool skip = false;         // the walk halted (backdrop replay): nothing pushed, no descent
  bool filtering = false;    // the subtree records for `filter`, `mix_blend_mode`, or deferred `mask_image`
  bool complex_mask = false; // recorded subtree needs effect-graph mask composition (Conic/Image or mask+filter)
  bool blending = false;     // recorded subtree composites via `Visual::mix_blend_mode`
  bool recording_3d = false; // the flattened 3D plane records for `CLSID_D2D13DTransform`
  bool waiting_start = false;  // backdrop replay descending to `start_at_` without painting ancestors
  uint32_t prev_isolate_root = 0u;
  D2D1::Matrix3x2F prev = D2D1::Matrix3x2F::Identity();
  D2D1::Matrix3x2F world = D2D1::Matrix3x2F::Identity();
  // While `filtering`: what the painter drew to before.
  ID2D1RenderTarget* outer_rt = nullptr;
  ID2D1DeviceContext* outer_dc = nullptr;
  const Rect* outer_dirty = nullptr;
  D2D1::Matrix3x2F outer_base = D2D1::Matrix3x2F::Identity();
  explicit operator bool() const noexcept { return !skip; }
};

/// The colour behind the root: its background, else the system window colour.
D2D1_COLOR_F root_fill(const NvWinVisualTree& tree, bool scrgb_linear) {
  const uint32_t bg = tree.root_background();
  if (tree.root_background_wide_color().has_value() && tree.root_background_wide_color()->is_visible()) {
    return d2d_internal::to_d2d_wide(*tree.root_background_wide_color(), scrgb_linear);
  }
  if (!tree.root_background_wide_color().has_value() && (bg >> 24u) != 0u) return to_d2d(bg);
  const COLORREF c = ::GetSysColor(COLOR_WINDOW);
  return D2D1::ColorF(GetRValue(c) / 255.0f, GetGValue(c) / 255.0f, GetBValue(c) / 255.0f, 1.0f);
}

/// Paints the visual tree in `NvWinVisualTree::walk` order; with a dirty rect, only nodes whose
/// painted area meets it draw (all are still traversed: children may overflow their parents).
class Painter {
 public:
  Painter(ID2D1RenderTarget* rt, ID2D1DeviceContext* dc, ID2D1Factory* factory, ID2D1SolidColorBrush* brush,
          const NvWinVisualTree& tree, const DirectWriteTextMeasurer& text, D2DPaintCache& cache,
          const Rect* dirty, bool offscreen, bool scrgb_linear) noexcept
      : rt_(rt), root_rt_(rt), dc_(dc), factory_(factory), brush_(brush), tree_(tree), text_(text), cache_(cache),
        dirty_(dirty), offscreen_(offscreen), scrgb_linear_(scrgb_linear) {}
  ~Painter() noexcept = default;

  /// The whole scene: the tree, then the open overlays over their scrims (stops once halted).
  void paint_scene(ID2D1SolidColorBrush* brush) {
    tree_.walk(*this);
    for (const NvOverlayItem& ov : tree_.top_layer().overlays()) {
      if (halted_) return;
      if (const host::ScrimColor scrim = host::ScrimColor::of(ov); scrim.painted()) {
        brush->SetColor(to_d2d(scrim.rgba()));
        rt_->FillRectangle(to_d2d(tree_.root_rect()), brush);
      }
      tree_.walk_overlay(ov, *this);
    }
  }

  Pushed enter(const WinNodeVisual& n, const PaintFrame& f) {
    Pushed p;
    if (halted_ || n.id == halt_at_ || (f.backface_culled && !n.transform.is_preserve_3d())) {
      if (n.id == halt_at_) halted_ = true;
      p.skip = true; return p;
    }
    if (start_at_ != 0u) {
      if (n.id != start_at_) { p.waiting_start = true; return p; }
      start_at_ = 0u;
    }
    const Rect& r = f.rect;
    rt_->GetTransform(&p.prev);
    const bool use_3d_fx = f.has_3d && !f.transform_3d.is_2d_affine() && !n.transform.is_preserve_3d() && !f.backface_culled && dc_ != nullptr;
    const host::Affine2D& m = f.transform;
    const D2D1::Matrix3x2F world = use_3d_fx ? D2D1::Matrix3x2F::Identity() : D2D1::Matrix3x2F(m.a, m.b, m.c, m.d, m.tx, m.ty);
    if (use_3d_fx) {
      if (ID2D1DeviceContext* rec = cache_.begin_recording(dc_, depth_)) {
        p.recording_3d = true; p.outer_rt = rt_; p.outer_dc = dc_; p.outer_dirty = dirty_; p.outer_base = base_inv_;
        rt_ = rec; dc_ = rec; dirty_ = nullptr; base_inv_ = D2D1::Matrix3x2F::Identity(); ++depth_;
        rt_->SetTransform(D2D1::Matrix3x2F::Identity());
      }
    } else {
      const D2D1::Matrix3x2F next = world * base_inv_;
      if (!(next.IsIdentity() && p.prev.IsIdentity())) { rt_->SetTransform(next); p.transformed = true; }
    }
    const auto mask_view = (n.has_mask_image() && !r.empty()) ? host::decode_mask_image(n.mask_image_bytes) : std::nullopt;
    const bool has_blend = n.visual.mix_blend_mode != NV_BLEND_MODE_NORMAL && host::is_valid_blend_mode(n.visual.mix_blend_mode);
    // Defer `mask-image` to `end_filter` for Conic/Image OR whenever paired with `filter` so
    // `mask-image` wraps outside `filter` (CSS effect order: blend -> opacity -> clip -> mask -> filter).
    const bool has_deferred_mask = mask_view.has_value() &&
        (mask_view->tag == NV_MASK_IMAGE_TAG_CONIC || mask_view->tag == NV_MASK_IMAGE_TAG_IMAGE || !n.filter.empty());
    p.prev_isolate_root = isolate_root_;
    if (n.visual.isolation == NV_ISOLATION_ISOLATE || n.visual.opacity < 0.999f || has_blend ||
        mask_view.has_value() || !n.filter.empty() || !n.backdrop_filter.empty() || n.transform.has_transform_ops()) {
      isolate_root_ = n.id;
    }
    const float radius = corner_radius(n, r);
    const bool has_shape = n.has_border_shape();
    const bool continuous = !has_shape && n.visual.corner_curve == NV_CORNER_CURVE_CONTINUOUS && radius > 0.0f;
    const bool own_visible = f.visible && !f.backface_culled;
    if (!n.backdrop_filter.empty() && own_visible && !r.empty() && (dirty_ == nullptr || dirty_->intersects(f.painted(r)))) {
      paint_backdrop(n, f, world, radius, continuous);
    }
    if (!has_blend) push_opacity_clip(n, r, p);
    if (!n.filter.empty() || has_deferred_mask || has_blend) {
      p.world = world; p.complex_mask = has_deferred_mask; p.blending = has_blend;
      begin_filter(p, world);
      if (has_blend) push_opacity_clip(n, r, p);
    }
    if (mask_view.has_value() && !has_deferred_mask) {
      if (auto mb = d2d_internal::build_mask_opacity_brush(rt_, *mask_view, r)) {
        p.mask_layer = push_layer(nullptr, 1.0f, &r, mb.Detach());
      }
    }
    if (own_visible && !r.empty() && (dirty_ == nullptr || dirty_->intersects(f.painted(r.inflate(n.shadow_reach))))) {
      cache_.paint_shadows(root_rt_, dc_, n, r, radius, false);
      paint_background(n, r, radius, continuous);
      cache_.paint_shadows(root_rt_, dc_, n, r, radius, true);
      const Rect content{r.x + n.content.x, r.y + n.content.y, n.content.width, n.content.height};
      const bool has_realizing = tree_.components().has_realizing_paint(n.primary_slot);
      if ((n.active_paint & tree_.components().paint_before_mask()).any()) paint_before_components(n, r, content, radius, continuous);
      if (!has_realizing && n.kind == host::NodeKind::Text) text(n, content);
    }
    if (n.clips() && !r.empty()) {
      if (has_shape) {
        const host::ResolvedSideBorder& s0 = n.resolved_borders.sides[0];
        const float bw = s0.visible() ? std::min(s0.width, 0.5f * std::min(r.width, r.height)) : 0.0f;
        if (ID2D1PathGeometry* inner_geom = build_box_shape_geometry(factory_, r, n.border_shape_bytes, bw)) {
          p.shape_clip = D2DGeometryClipGuard(rt_, inner_geom, to_d2d(r), /*take_mask=*/true);
        } else { rt_->PushAxisAlignedClip(D2D1::RectF(0.0f, 0.0f, 0.0f, 0.0f), D2D1_ANTIALIAS_MODE_ALIASED); p.axis_clip = true; }
      } else if (radius > 0.0f) { p.clip = push_layer(box_geometry(r, radius, continuous), 1.0f, &r); }
      else { p.axis_clip = push_rect_clip(r, p.clip); }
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
    if (p.skip || p.waiting_start) return;
    isolate_root_ = p.prev_isolate_root;
    pop_layer(p.fade_x); pop_layer(p.fade_y);
    if (p.axis_clip) rt_->PopAxisAlignedClip();
    p.shape_clip.reset(); pop_layer(p.clip);
    if (!halted_ && !f.backface_culled) paint_after_children(n, f);
    pop_layer(p.mask_layer);
    if (p.blending) pop_opacity_clip(p);
    if (p.filtering) end_filter(n, f, p);
    if (!p.blending) pop_opacity_clip(p);
    if (p.recording_3d) {
      --depth_; rt_ = p.outer_rt; dc_ = p.outer_dc; dirty_ = p.outer_dirty; base_inv_ = p.outer_base;
      if (const Microsoft::WRL::ComPtr<ID2D1CommandList> list = cache_.end_recording(depth_)) {
        rt_->SetTransform(base_inv_);
        cache_.draw_3d_transform(dc_, list.Get(), f.transform_3d);
        rt_->SetTransform(p.prev);
      }
    }
    if (p.transformed) rt_->SetTransform(p.prev);
  }

 private:
  void push_opacity_clip(const WinNodeVisual& n, const Rect& r, Pushed& p) {
    if (n.visual.opacity < 0.999f) p.group = push_layer(nullptr, n.visual.opacity, nullptr);
    if (n.has_clip_path() && !r.empty()) {
      if (ID2D1Geometry* cg = build_box_shape_geometry(factory_, r, n.clip_path_bytes, 0.0f)) p.clip_path = push_layer(cg, 1.0f, &r);
      else { rt_->PushAxisAlignedClip(D2D1::RectF(0.0f, 0.0f, 0.0f, 0.0f), D2D1_ANTIALIAS_MODE_ALIASED); p.clip_path_empty = true; }
    }
  }
  void pop_opacity_clip(Pushed& p) {
    if (p.clip_path_empty) rt_->PopAxisAlignedClip();
    pop_layer(p.clip_path); pop_layer(p.group);
  }
  /// Scrollbar thumbs, border, outline and foreground components, over the children.
  void paint_after_children(const WinNodeVisual& n, const PaintFrame& f) {
    const Rect& r = f.rect;
    if (f.visible && (dirty_ == nullptr || dirty_->intersects(f.painted(r)))) paint_scrollbar_thumbs(n, r);
    const float radius = corner_radius(n, r);
    const bool has_shape = n.has_border_shape();
    const bool continuous = !has_shape && n.visual.corner_curve == NV_CORNER_CURVE_CONTINUOUS;
    if (f.visible && n.resolved_borders.has_visible_border() && (dirty_ == nullptr || dirty_->intersects(f.painted(r)))) {
      d2d_internal::paint_box_borders_d2d(rt_, factory_, brush_, cache_, n, r, radius, continuous);
    }
    if (f.visible && n.resolved_borders.has_visible_ring() &&
        (dirty_ == nullptr || dirty_->intersects(f.painted(r.inflate(n.shadow_reach))))) {
      d2d_internal::paint_focus_ring_d2d(rt_, factory_, brush_, cache_, n, r, radius, continuous);
    }
    if (f.visible && n.visual.outline_style != NV_BORDER_STYLE_NONE && (n.visual.outline_color >> 24u) != 0u &&
        (dirty_ == nullptr || dirty_->intersects(f.painted(r.inflate(n.shadow_reach))))) {
      d2d_internal::paint_box_outline_d2d(rt_, factory_, brush_, cache_, n, r, continuous);
    }
    if (f.visible && !r.empty() && (n.active_paint & tree_.components().paint_foreground_mask()).any() &&
        (dirty_ == nullptr || dirty_->intersects(f.painted(r)))) {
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
  }

  /// Redirects the node's paint and its subtree's into a recording in its untransformed space.
  /// The whole subtree records (no dirty culling): a blur near the dirty edge samples it.
  void begin_filter(Pushed& p, const D2D1::Matrix3x2F& world) {
    D2D1::Matrix3x2F inv = world;
    ID2D1DeviceContext* rec = inv.Invert() ? cache_.begin_recording(dc_, depth_) : nullptr;
    if (rec == nullptr) return;
    p.filtering = true; p.outer_rt = rt_; p.outer_dc = dc_; p.outer_dirty = dirty_; p.outer_base = base_inv_;
    rt_ = rec; dc_ = rec; dirty_ = nullptr; base_inv_ = inv; ++depth_;
  }

  /// Ends `begin_filter`: draws the recorded subtree through `filter`, deferred `mask_image`, and `mix_blend_mode`.
  void end_filter(const WinNodeVisual& n, const PaintFrame& f, Pushed& p) {
    --depth_; rt_ = p.outer_rt; dc_ = p.outer_dc; dirty_ = p.outer_dirty; base_inv_ = p.outer_base;
    const Microsoft::WRL::ComPtr<ID2D1CommandList> list = cache_.end_recording(depth_);
    if (!list) return;
    Microsoft::WRL::ComPtr<ID2D1Image> cur = list;
    if (!n.filter.empty()) {
      if (ID2D1Image* f_out = cache_.filter_output(dc_, n.id, false, n.filter, cur.Get(), nullptr)) cur = f_out;
    }
    std::vector<Microsoft::WRL::ComPtr<ID2D1Effect>> keep_alive;
    if (p.complex_mask) {
      if (const auto m = host::decode_mask_image(n.mask_image_bytes)) {
        if (auto masked = d2d_internal::apply_complex_mask_effect(dc_, factory_, brush_, cache_, cur.Get(), *m,
                                                                  f.rect, depth_, keep_alive)) {
          cur = std::move(masked);
        }
      }
    }
    if (p.blending) {
      const float outset = std::max(n.shadow_reach, n.filter.paint_outset());
      const Rect blend_box = f.rect.inflate(outset);
      Microsoft::WRL::ComPtr<ID2D1CommandList> bg_list;
      D2D1::Matrix3x2F inv = p.world;
      if (backdrop_nesting_ < kMaxBackdropNesting && inv.Invert()) {
        if (ID2D1DeviceContext* rec = cache_.begin_recording(dc_, depth_)) {
          const Rect area = f.painted(blend_box);
          Painter below(rec, rec, factory_, brush_, tree_, text_, cache_, &area, offscreen_, scrgb_linear_);
          below.root_rt_ = root_rt_; below.base_inv_ = inv; below.depth_ = depth_ + 1u;
          below.halt_at_ = n.id; below.start_at_ = p.prev_isolate_root; below.backdrop_nesting_ = backdrop_nesting_ + 1u;
          rec->SetTransform(inv);
          if (p.prev_isolate_root == 0u) {
            brush_->SetColor(root_fill(tree_, scrgb_linear_));
            rec->FillRectangle(to_d2d(tree_.root_rect()), brush_);
          }
          below.paint_scene(brush_);
          bg_list = cache_.end_recording(depth_);
        }
      }
      d2d_internal::draw_blended_image(dc_, bg_list.Get(), cur.Get(), n.visual.mix_blend_mode, blend_box);
      return;
    }
    dc_->DrawImage(cur.Get(), nullptr, nullptr, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
  }

  /// The scene painted before `n` (replayed into a recording in `n`'s untransformed space, culled
  /// to its box), cropped to its box, filtered, and drawn clipped to its border shape.
  void paint_backdrop(const WinNodeVisual& n, const PaintFrame& f, const D2D1::Matrix3x2F& world, float radius,
                      bool continuous) {
    D2D1::Matrix3x2F inv = world;
    if (backdrop_nesting_ >= kMaxBackdropNesting || !inv.Invert()) return;
    ID2D1DeviceContext* rec = cache_.begin_recording(dc_, depth_);
    if (rec == nullptr) return;
    const Rect area = f.painted(f.rect);
    {
      Painter below(rec, rec, factory_, brush_, tree_, text_, cache_, &area, offscreen_, scrgb_linear_);
      below.root_rt_ = root_rt_; below.base_inv_ = inv; below.depth_ = depth_ + 1u;
      below.halt_at_ = n.id; below.backdrop_nesting_ = backdrop_nesting_ + 1u;
      rec->SetTransform(inv);
      brush_->SetColor(root_fill(tree_, scrgb_linear_));
      rec->FillRectangle(to_d2d(tree_.root_rect()), brush_);
      below.paint_scene(brush_);
    }
    const Microsoft::WRL::ComPtr<ID2D1CommandList> list = cache_.end_recording(depth_);
    ID2D1Image* out = list ? cache_.filter_output(dc_, n.id, true, n.backdrop_filter, list.Get(), &f.rect) : nullptr;
    if (out == nullptr) return;
    const Rect& r = f.rect;
    if (n.has_border_shape()) {
      if (ID2D1PathGeometry* g = build_box_shape_geometry(factory_, r, n.border_shape_bytes, 0.0f)) {
        D2DGeometryClipGuard guard(rt_, g, to_d2d(r), /*take_mask=*/true);
        if (guard.active()) dc_->DrawImage(out, nullptr, nullptr, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
      }
    } else {
      Layer clip;
      bool axis = false;
      if (push_clip(r, radius, continuous, clip, axis)) {
        dc_->DrawImage(out, nullptr, nullptr, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
        pop_clip(clip, axis);
      }
    }
  }

  ID2D1Geometry* rounded(const Rect& r, float radius) const {
    ID2D1RoundedRectangleGeometry* g = nullptr;
    if (factory_ == nullptr || FAILED(factory_->CreateRoundedRectangleGeometry(D2D1::RoundedRect(to_d2d(r), radius, radius), &g))) {
      return nullptr;
    }
    return g;
  }

  ID2D1Geometry* box_geometry(const Rect& r, float radius, bool continuous) const {
    if (!continuous || radius <= 0.0f) return rounded(r, radius);
    if (ID2D1PathGeometry* pg = d2d_internal::build_continuous_rrect_geometry(factory_, r, radius)) return pg;
    return rounded(r, radius);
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
    rt_->PopLayer(); l.layer->Release();
    if (l.mask != nullptr) l.mask->Release();
    if (l.opacity_brush != nullptr) l.opacity_brush->Release();
    l = Layer{};
  }

  /// Clips to the node's rounded/continuous rect (or plain rect); `false` when a clip could not
  /// be built (nothing pushed: the caller must not draw unclipped).
  bool push_clip(const Rect& r, float radius, bool continuous, Layer& layer, bool& axis) {
    if (radius <= 0.0f) {
      axis = push_rect_clip(r, layer);
      return axis || layer.pushed();
    }
    ID2D1Geometry* mask = box_geometry(r, radius, continuous);
    if (mask == nullptr) return false;
    layer = push_layer(mask, 1.0f, &r);
    return layer.pushed();
  }

  /// Clips to rect `r`. `PushAxisAlignedClip` clips to the bounding box of a rect under a rotated
  /// or skewed world transform (`nv.transform`), so there the exact rect goes through a geometry
  /// layer. `true` when an axis-aligned clip was pushed; pop with `pop_clip`.
  bool push_rect_clip(const Rect& r, Layer& layer) {
    D2D1::Matrix3x2F m;
    rt_->GetTransform(&m);
    if (std::fabs(m._12) <= 1e-6f && std::fabs(m._21) <= 1e-6f) {
      rt_->PushAxisAlignedClip(to_d2d(r), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
      return true;
    }
    layer = push_layer(rounded(r, 0.0f), 1.0f, &r);
    if (layer.pushed()) return false;
    rt_->PushAxisAlignedClip(D2D1::RectF(0.0f, 0.0f, 0.0f, 0.0f), D2D1_ANTIALIAS_MODE_ALIASED);  // fail closed
    return true;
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

  /// The box's background (gradient, wide-gamut or sRGB solid) in its border shape or rounded rect.
  void paint_background(const WinNodeVisual& n, const Rect& r, float radius, bool continuous) {
    const std::span<const uint8_t> shape =
        n.has_border_shape() ? std::span<const uint8_t>(n.border_shape_bytes) : std::span<const uint8_t>{};
    if (n.background_gradient.has_value()) {
      if (n.background_gradient->kind == host::BackgroundFill::Kind::Conic) {
        if (ID2D1Geometry* g = !shape.empty() ? static_cast<ID2D1Geometry*>(build_box_shape_geometry(factory_, r, shape, 0.0f)) : box_geometry(r, radius, continuous)) {
          { D2DGeometryClipGuard guard(rt_, g, to_d2d(r)); if (guard.active()) d2d_internal::fill_conic_wedges(rt_, factory_, brush_, cache_, *n.background_gradient, r); }
          g->Release(); return;
        }
      } else if (const auto brush = d2d_internal::gradient_brush(rt_, *n.background_gradient, r)) {
        fill_brush(r, radius, continuous, shape, brush.Get()); return;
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
    WinPaintContext ctx{rt_, dc_, factory_, brush_, &text_, !offscreen_ && n.native_view.hwnd != nullptr, root_rt_};
    (void)tree_.components().paint_node(ctx, n.id, n.primary_slot, n.active_paint, layer,
                                        NvLayoutRect{0.0f, 0.0f, content.width, content.height});
    rt_->SetTransform(prev);
  }

  /// BeforeBorders `PaintComponent` content placed in `content`, trimmed to the content edge curve
  /// (CSS Backgrounds 3 §5.3: the box's corners inset by its border and padding).
  void paint_before_components(const WinNodeVisual& n, const Rect& r, const Rect& content, float radius,
                               bool continuous) {
    const float inset = std::max(0.0f, std::min(content.x - r.x, content.y - r.y));
    if (n.has_border_shape()) {
      if (ID2D1PathGeometry* g = build_box_shape_geometry(factory_, r, n.border_shape_bytes, inset)) {
        D2DGeometryClipGuard guard(rt_, g, to_d2d(r), /*take_mask=*/true);
        if (guard.active()) paint_components_local(n, content, host::PaintLayer::BeforeBorders);
      }
      return;
    }
    Layer clip;
    bool axis = false;
    if (!push_clip(content, std::max(0.0f, radius - inset), continuous, clip, axis)) return;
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
    D2D1_DRAW_TEXT_OPTIONS options =
        style.max_lines > 0u || n.clips() ? D2D1_DRAW_TEXT_OPTIONS_CLIP : D2D1_DRAW_TEXT_OPTIONS_NONE;
    shifted_.clear();
    bool masked = false;  // a hidden run paints in a transparent brush, which color glyphs ignore
    if (!runs.empty()) {
      std::vector<DWRITE_HIT_TEST_METRICS> bg_metrics;
      bool bg_clipped = false, bg_axis = false;
      Layer bg_clip;
      UINT32 u16_pos = 0u;
      for (const WinTextRun& run : runs) {
        if (static_cast<size_t>(run.text_off) + static_cast<size_t>(run.text_len) > shown.size()) continue;
        const UINT32 len = static_cast<UINT32>(host::utf8_to_wstring_lossy(std::string_view(shown).substr(run.text_off, run.text_len)).size());
        if (len > 0u) {
          const bool hidden = (run.flags & NV_TEXT_RUN_FLAG_HIDDEN) != 0u;
          masked = masked || hidden;
          if (!hidden && (run.background >> 24u) != 0u) {
            UINT32 metric_count = 0u;
            const HRESULT probe = layout->HitTestTextRange(u16_pos, len, r.x, r.y, nullptr, 0u, &metric_count);
            if ((probe == HRESULT_FROM_WIN32(ERROR_INSUFFICIENT_BUFFER) || SUCCEEDED(probe)) && metric_count > 0u) {
              bg_metrics.resize(metric_count);
              if (SUCCEEDED(layout->HitTestTextRange(u16_pos, len, r.x, r.y, bg_metrics.data(), metric_count,
                                                     &metric_count))) {
                if (!bg_clipped && options == D2D1_DRAW_TEXT_OPTIONS_CLIP) {
                  bg_axis = push_rect_clip(r, bg_clip);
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
          if (ID2D1SolidColorBrush* rb = cache_.solid_brush(root_rt_, hidden ? 0u : run.color, alpha)) {
            (void)layout->SetDrawingEffect(rb, DWRITE_TEXT_RANGE{u16_pos, len});
            if (run.baseline_shift != 0.0f && !hidden) shifted_.push_back({u16_pos, len, run.baseline_shift, rb});
          }
        }
        u16_pos += len;
      }
      if (bg_clipped) pop_clip(bg_clip, bg_axis);
    }
    brush_->SetColor(to_d2d(style.color, alpha));
    // A line clamp or a clipping box ends at the layout box: lines DirectWrite laid out past
    // its max height must not paint (`CLIP` clips to the layout box).
    // Color glyphs (emoji) unless ranges are masked with a transparent brush (hidden runs, shift passes).
    if (!masked && shifted_.empty()) options = options | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT;
    draw_text_layout(rt_, layout, D2D1::Point2F(r.x, r.y), brush_, options, shifted_,
                     shifted_.empty() ? nullptr : cache_.solid_brush(root_rt_, 0u, 1.0f));
    d2d_internal::draw_styled_text_decorations(rt_, factory_, brush_, cache_, layout, r, shown, style, runs);
  }

  /// A backdrop replay inside a backdrop replay is painted; one level deeper is not.
  static constexpr uint32_t kMaxBackdropNesting = 2u;

  ID2D1RenderTarget* rt_;       // where paint goes now (the target, or a filter recording)
  ID2D1RenderTarget* root_rt_;  // the frame's target: owns the cache's brushes and shadows
  ID2D1DeviceContext* dc_;  // `rt_`'s Direct2D 1.1 face (effects); null before Windows 8
  ID2D1Factory* factory_;
  ID2D1SolidColorBrush* brush_;
  const NvWinVisualTree& tree_;
  const DirectWriteTextMeasurer& text_;
  D2DPaintCache& cache_;
  const Rect* dirty_;
  bool offscreen_;
  bool scrgb_linear_;
  D2D1::Matrix3x2F base_inv_ = D2D1::Matrix3x2F::Identity();  // inverse of the recording node's transform
  uint32_t depth_ = 0u;               // recordings open around the current node
  uint32_t halt_at_ = 0u;             // backdrop replay: the node whose backdrop is recorded
  uint32_t start_at_ = 0u;            // backdrop replay: nearest isolating stacking-context root
  uint32_t isolate_root_ = 0u;        // nearest enclosing isolating stacking-context node id
  uint32_t backdrop_nesting_ = 0u;
  bool halted_ = false;
  std::vector<ShiftedRange> shifted_;  // text(): runs painted off their baseline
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
  rt->Clear(root_fill(tree, scrgb_linear));  // (Clear honours the axis-aligned clip)
  Microsoft::WRL::ComPtr<ID2D1DeviceContext> dc;  // every render target is one since Windows 8
  (void)rt->QueryInterface(IID_PPV_ARGS(&dc));
  Painter painter(rt, dc.Get(), factory, brush, tree, text, cache, dirty, offscreen, scrgb_linear);
  painter.paint_scene(brush);
  if (dirty != nullptr) rt->PopAxisAlignedClip();
  hr = rt->EndDraw();
  cache.end_frame();
  brush->Release();
  cache.prune(tree);
  return hr;
}

}  // namespace nv::win
