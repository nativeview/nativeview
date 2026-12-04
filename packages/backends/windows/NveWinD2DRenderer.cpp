// Direct2D painting of the retained `NveWinVisualTree` (shadows, backgrounds, images, DirectWrite
// text, rounded clips, borders, opacity groups, and registered `WinPaintComponent` plugins).
// Values arrive sealed (`read_node`, `decode_box_shadows`): nothing here re-validates them.
#include "NveWinD2DInternal.hpp"

#include <algorithm>
#include <cmath>
#include <vector>

namespace nve::win {

using d2d_internal::to_d2d;

namespace {

float corner_radius(const WinNodeVisual& n, const Rect& r) noexcept {
  return std::min(n.visual.border_radius, 0.5f * std::min(r.width, r.height));
}

/// One pushed `ID2D1Layer` (opacity group and/or geometric clip) with the geometry it owns.
struct Layer {
  ID2D1Layer* layer = nullptr;
  ID2D1Geometry* mask = nullptr;
  [[nodiscard]] bool pushed() const noexcept { return layer != nullptr; }
};

/// What `enter` pushed, handed back to `leave` (the walk keeps it on its own stack).
struct Pushed {
  Layer group;  // opacity
  Layer clip;   // rounded overflow clip
  bool axis_clip = false;
  explicit operator bool() const noexcept { return true; }  // always descend
};

/// Paints the visual tree in `NveWinVisualTree::walk` order; with a dirty rect, only nodes whose
/// painted area meets it draw (all are still traversed: children may overflow their parents).
class Painter {
 public:
  Painter(ID2D1RenderTarget* rt, ID2D1DeviceContext* dc, ID2D1Factory* factory, ID2D1SolidColorBrush* brush,
          const NveWinVisualTree& tree, const DirectWriteTextMeasurer& text, D2DPaintCache& cache,
          const Rect* dirty) noexcept
      : rt_(rt), dc_(dc), factory_(factory), brush_(brush), tree_(tree), text_(text), cache_(cache), dirty_(dirty) {}

  Pushed enter(const WinNodeVisual& n, const PaintFrame& f) {
    Pushed p;
    const Rect& r = f.rect;
    if (n.visual.opacity < 0.999f) p.group = push_layer(nullptr, n.visual.opacity, nullptr);
    const float radius = corner_radius(n, r);
    if (f.visible && !r.empty() && (dirty_ == nullptr || dirty_->intersects(r.inflate(n.shadow_reach)))) {
      cache_.paint_shadows(rt_, dc_, n, r, radius, false);
      if ((n.visual.background >> 24u) != 0u) fill(r, radius, n.visual.background, 1.0f);
      // CSS: inset shadows are cast into the padding box (the border box minus the border).
      const float bw = std::min(n.visual.border_width, 0.5f * std::min(r.width, r.height));
      cache_.paint_shadows(rt_, dc_, n, Rect{r.x + bw, r.y + bw, r.width - 2.0f * bw, r.height - 2.0f * bw},
                           std::max(0.0f, radius - bw), true);
      // Content draws in the content box (inside border and padding), clipped to the box.
      const Rect content{r.x + n.content.x, r.y + n.content.y, n.content.width, n.content.height};
      const bool has_realizing = tree_.components().has_realizing_paint(n.primary_slot);
      const bool has_before_paint = (n.active_paint & tree_.components().paint_before_mask()).any();
      if ((!has_realizing && !n.image.empty()) || has_before_paint) {
        media(n, r, content, radius, has_before_paint, has_realizing);
      }
      if (!has_realizing && (n.kind == host::NodeKind::Text || n.kind == host::NodeKind::TextInput)) text(n, content);
    }
    if (n.clips() && !r.empty()) {
      if (radius > 0.0f) {
        p.clip = push_layer(rounded(r, radius), 1.0f, &r);
      } else {
        rt_->PushAxisAlignedClip(to_d2d(r), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        p.axis_clip = true;
      }
    }
    return p;
  }

  void leave(const WinNodeVisual& n, const PaintFrame& f, Pushed& p) {
    if (p.axis_clip) rt_->PopAxisAlignedClip();
    pop_layer(p.clip);
    const Rect& r = f.rect;
    const float bw = n.visual.border_width;
    if (f.visible && bw > 0.0f && (n.visual.border_color >> 24u) != 0u && (dirty_ == nullptr || dirty_->intersects(r))) {
      const float half = 0.5f * bw;
      const Rect inset{r.x + half, r.y + half, r.width - bw, r.height - bw};
      if (!inset.empty()) {
        brush_->SetColor(to_d2d(n.visual.border_color));
        const float rr = std::max(0.0f, corner_radius(n, r) - half);
        if (rr > 0.0f) {
          rt_->DrawRoundedRectangle(D2D1::RoundedRect(to_d2d(inset), rr, rr), brush_, bw);
        } else {
          rt_->DrawRectangle(to_d2d(inset), brush_, bw);
        }
      }
    }
    if (f.visible && !r.empty() && (n.active_paint & tree_.components().paint_foreground_mask()).any() &&
        (dirty_ == nullptr || dirty_->intersects(r))) {
      const Rect content{r.x + n.content.x, r.y + n.content.y, n.content.width, n.content.height};
      if (!content.empty()) {
        Layer fg_clip;
        bool fg_axis = false;
        if (push_clip(r, corner_radius(n, r), fg_clip, fg_axis)) {
          paint_components_local(n, content, host::PaintLayer::Foreground);
          pop_clip(fg_clip, fg_axis);
        }
      }
    }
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

  /// Pushes a layer (takes `mask`; `bounds` limits its surface, null = whole target). A failed
  /// layer creation releases `mask` and pushes nothing.
  Layer push_layer(ID2D1Geometry* mask, float opacity, const Rect* bounds) {
    Layer l;
    if (FAILED(rt_->CreateLayer(nullptr, &l.layer)) || l.layer == nullptr) {
      if (mask != nullptr) mask->Release();
      return Layer{};
    }
    l.mask = mask;
    rt_->PushLayer(D2D1::LayerParameters(bounds != nullptr ? to_d2d(*bounds) : D2D1::InfiniteRect(), mask,
                                         D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1::IdentityMatrix(), opacity, nullptr,
                                         D2D1_LAYER_OPTIONS_NONE),
                   l.layer);
    return l;
  }

  void pop_layer(Layer& l) {
    if (!l.pushed()) return;
    rt_->PopLayer();
    l.layer->Release();
    if (l.mask != nullptr) l.mask->Release();
    l = Layer{};
  }

  /// Clips to the node's rounded rect (or its plain rect); `false` when a rounded clip could not
  /// be built (nothing pushed: the caller must not draw unclipped).
  bool push_clip(const Rect& r, float radius, Layer& layer, bool& axis) {
    if (radius <= 0.0f) {
      rt_->PushAxisAlignedClip(to_d2d(r), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
      axis = true;
      return true;
    }
    ID2D1Geometry* mask = rounded(r, radius);
    if (mask == nullptr) return false;
    layer = push_layer(mask, 1.0f, &r);
    return layer.pushed();
  }

  void pop_clip(Layer& layer, bool axis) {
    if (axis) rt_->PopAxisAlignedClip();
    pop_layer(layer);
  }

  void fill(const Rect& r, float radius, uint32_t rgba, float alpha) {
    brush_->SetColor(to_d2d(rgba, alpha));
    if (radius > 0.0f) {
      rt_->FillRoundedRectangle(D2D1::RoundedRect(to_d2d(r), radius, radius), brush_);
    } else {
      rt_->FillRectangle(to_d2d(r), brush_);
    }
  }

  /// Translates `rt_` to `content` origin and invokes `PaintComponent::paint` with node-local
  /// `{0, 0, content.width, content.height}`, matching the `component_registry.hpp` contract.
  void paint_components_local(const WinNodeVisual& n, const Rect& content, host::PaintLayer layer) {
    if (content.empty()) return;
    D2D1::Matrix3x2F prev = D2D1::Matrix3x2F::Identity();
    rt_->GetTransform(&prev);
    rt_->SetTransform(D2D1::Matrix3x2F::Translation(content.x, content.y) * prev);
    WinPaintContext ctx{rt_, dc_, factory_, brush_};
    (void)tree_.components().paint_node(ctx, n.id, n.primary_slot, n.active_paint, layer,
                                        NveLayoutRect{0.0f, 0.0f, content.width, content.height});
    rt_->SetTransform(prev);
  }

  /// Image and BeforeBorders `PaintComponent` content placed in `content`, clipped to `r`.
  void media(const WinNodeVisual& n, const Rect& r, const Rect& content, float radius, bool has_before_paint,
             bool has_realizing) {
    Layer clip;
    bool axis = false;
    if (!push_clip(r, radius, clip, axis)) return;
    if (!has_realizing) {
      if (ID2D1Bitmap* bmp = n.image.empty() ? nullptr : cache_.bitmap(rt_, n.image)) {
        const D2D1_SIZE_F size = bmp->GetSize();
        if (const auto placed = place_image(n.image_fit, content, size.width, size.height)) {
          const D2D1_RECT_F src = to_d2d(placed->src);
          rt_->DrawBitmap(bmp, to_d2d(placed->dst), 1.0f, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, &src);
        }
      }
    }
    if (has_before_paint) paint_components_local(n, content, host::PaintLayer::BeforeBorders);
    pop_clip(clip, axis);
  }

  void text(const WinNodeVisual& n, const Rect& r) {
    std::string shown;
    float alpha = 1.0f;
    TextPaint style = n.text_style;
    if (n.kind == host::NodeKind::TextInput) {  // the live window overlays an EDIT; screenshots see this
      if (n.input.value.empty()) {
        shown = n.input.placeholder;
        alpha = 0.5f;
      } else if (n.input.secure) {
        for (const char c : n.input.value) {
          if ((static_cast<unsigned char>(c) & 0xC0u) != 0x80u) shown += "\xE2\x80\xA2";  // one bullet per code point
        }
      } else {
        shown = n.input.value;
      }
      if (!n.input.multiline) {
        style.white_space = NVE_WHITE_SPACE_NO_WRAP;
      } else {
        style.overflow_wrap = NVE_OVERFLOW_WRAP_ANYWHERE;  // a text area breaks long words (`break-word`)
      }
    } else {
      shown = n.text;
    }
    const std::span<const WinTextRun> runs =
        n.kind == host::NodeKind::TextInput ? std::span<const WinTextRun>() : std::span<const WinTextRun>(n.text_runs);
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
          const bool hidden = (run.flags & NVE_TEXT_RUN_FLAG_HIDDEN) != 0u;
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
  const NveWinVisualTree& tree_;
  const DirectWriteTextMeasurer& text_;
  D2DPaintCache& cache_;
  const Rect* dirty_;
};

}  // namespace

HRESULT paint_visual_tree_d2d(ID2D1RenderTarget* rt, ID2D1Factory* factory, const NveWinVisualTree& tree,
                              const DirectWriteTextMeasurer& text, D2DPaintCache& cache, const Rect* dirty) {
  if (rt == nullptr) return E_INVALIDARG;
  ID2D1SolidColorBrush* brush = nullptr;
  HRESULT hr = rt->CreateSolidColorBrush(D2D1::ColorF(D2D1::ColorF::Black), &brush);
  if (FAILED(hr)) return hr;
  rt->BeginDraw();
  rt->SetTransform(D2D1::Matrix3x2F::Identity());
  if (dirty != nullptr) rt->PushAxisAlignedClip(to_d2d(*dirty), D2D1_ANTIALIAS_MODE_ALIASED);
  const uint32_t bg = tree.root_background();
  if ((bg >> 24u) != 0u) {
    rt->Clear(to_d2d(bg));  // (Clear honours the axis-aligned clip)
  } else {  // a transparent root shows the system window colour
    const COLORREF c = ::GetSysColor(COLOR_WINDOW);
    rt->Clear(D2D1::ColorF(GetRValue(c) / 255.0f, GetGValue(c) / 255.0f, GetBValue(c) / 255.0f, 1.0f));
  }
  Microsoft::WRL::ComPtr<ID2D1DeviceContext> dc;  // every render target is one since Windows 8
  (void)rt->QueryInterface(IID_PPV_ARGS(&dc));
  Painter painter(rt, dc.Get(), factory, brush, tree, text, cache, dirty);
  tree.walk(painter);
  for (const NveOverlayItem& ov : tree.top_layer().overlays()) {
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

}  // namespace nve::win
