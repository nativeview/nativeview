// `nv.checkbox` Windows `PaintComponent` plugin: portable snapshot preparation + Direct2D tri-state
// checkbox painting under `#if defined(_WIN32)`.
#include <nv/checkbox/windows/paint_component.hpp>

#include <algorithm>
#include <cmath>

namespace nv::checkbox_windows {

#if defined(_WIN32)
bool render_checkbox_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, const D2D1_RECT_F& bounds,
                            const checkbox::CheckboxEntry& entry, ID2D1Factory* factory,
                            ID2D1StrokeStyle* round_stroke) noexcept {
  if (rt == nullptr || brush == nullptr || !std::isfinite(bounds.left) || !std::isfinite(bounds.top)) return false;
  const float w = bounds.right - bounds.left;
  const float h = bounds.bottom - bounds.top;
  const auto geom = checkbox::compute_checkbox_geometry(entry, w, h);
  if (!geom) return false;

  const auto to_d2d = [](host::Rgba c) noexcept {
    return D2D1::ColorF(c.r() / 255.0f, c.g() / 255.0f, c.b() / 255.0f, c.a() / 255.0f);
  };

  D2D1::Matrix3x2F prev = D2D1::Matrix3x2F::Identity();
  rt->GetTransform(&prev);
  rt->PushAxisAlignedClip(bounds, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
  rt->SetTransform(D2D1::Matrix3x2F::Translation(bounds.left, bounds.top) * prev);

  if (geom->draw_fill) {
    brush->SetColor(to_d2d(geom->fill_color));
    rt->FillRoundedRectangle(
        D2D1::RoundedRect(D2D1::RectF(geom->box_x, geom->box_y, geom->box_x + geom->box_size,
                                      geom->box_y + geom->box_size),
                          geom->radius, geom->radius),
        brush);
  }
  if (geom->draw_border && geom->border_width > 0.0f) {
    const float half = geom->border_width * 0.5f;
    const float inner = std::max(0.0f, geom->box_size - geom->border_width);
    const float ir = std::max(0.0f, geom->radius - half);
    brush->SetColor(to_d2d(geom->border_color));
    rt->DrawRoundedRectangle(
        D2D1::RoundedRect(D2D1::RectF(geom->box_x + half, geom->box_y + half, geom->box_x + half + inner,
                                      geom->box_y + half + inner),
                          ir, ir),
        brush, geom->border_width);
  }
  if (geom->active) {
    brush->SetColor(to_d2d(geom->glyph_color));
    if (geom->is_checked) {
      bool drew_path = false;
      if (factory != nullptr) {
        ID2D1PathGeometry* path = nullptr;
        if (SUCCEEDED(factory->CreatePathGeometry(&path)) && path != nullptr) {
          ID2D1GeometrySink* sink = nullptr;
          if (SUCCEEDED(path->Open(&sink)) && sink != nullptr) {
            sink->BeginFigure(D2D1::Point2F(geom->p0x, geom->p0y), D2D1_FIGURE_BEGIN_HOLLOW);
            sink->AddLine(D2D1::Point2F(geom->p1x, geom->p1y));
            sink->AddLine(D2D1::Point2F(geom->p2x, geom->p2y));
            sink->EndFigure(D2D1_FIGURE_END_OPEN);
            if (SUCCEEDED(sink->Close())) {
              rt->DrawGeometry(path, brush, geom->glyph_stroke_width, round_stroke);
              drew_path = true;
            }
            sink->Release();
          }
          path->Release();
        }
      }
      if (!drew_path) {
        rt->DrawLine(D2D1::Point2F(geom->p0x, geom->p0y), D2D1::Point2F(geom->p1x, geom->p1y), brush,
                     geom->glyph_stroke_width, round_stroke);
        rt->DrawLine(D2D1::Point2F(geom->p1x, geom->p1y), D2D1::Point2F(geom->p2x, geom->p2y), brush,
                     geom->glyph_stroke_width, round_stroke);
      }
    } else {
      rt->DrawLine(D2D1::Point2F(geom->p0x, geom->p0y), D2D1::Point2F(geom->p1x, geom->p1y), brush,
                   geom->glyph_stroke_width, round_stroke);
    }
  }

  rt->SetTransform(prev);
  rt->PopAxisAlignedClip();
  return true;
}
#endif

namespace {

class WinCheckboxPaintComponent final : public nv::win::WinPaintComponent {
 public:
  ~WinCheckboxPaintComponent() override { prune_resources(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_CHECKBOX_DESC.key; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::checkbox::measure_checkbox_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t>, host::ResourceBinder&, host::ResourceLookup,
                     host::PaintInvalidator invalidator, bool full) override {
    state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners, invalidator, full);
  }

  bool paint(nv::win::WinPaintContext& ctx, uint32_t node_id, const NvLayoutRect& content_rect) override {
#if defined(_WIN32)
    if (ctx.native_overlay_active) return false;
    const checkbox::CheckboxEntry* e = state_.find(node_id);
    if (e == nullptr) return false;
    if (ctx.factory != cached_factory_) {
      if (round_stroke_ != nullptr) {
        round_stroke_->Release();
        round_stroke_ = nullptr;
      }
      cached_factory_ = ctx.factory;
      if (cached_factory_ != nullptr) {
        const D2D1_STROKE_STYLE_PROPERTIES props = D2D1::StrokeStyleProperties(
            D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_LINE_JOIN_ROUND);
        (void)cached_factory_->CreateStrokeStyle(&props, nullptr, 0u, &round_stroke_);
      }
    }
    const D2D1_RECT_F bounds = D2D1::RectF(content_rect.x, content_rect.y, content_rect.x + content_rect.width,
                                           content_rect.y + content_rect.height);
    return render_checkbox_to_d2d(ctx.rt, ctx.brush, bounds, *e, ctx.factory, round_stroke_);
#else
    (void)ctx;
    (void)node_id;
    (void)content_rect;
    return false;
#endif
  }

  void clear() noexcept override { state_.clear(); }

  void prune_resources() noexcept override {
#if defined(_WIN32)
    if (round_stroke_ != nullptr) {
      round_stroke_->Release();
      round_stroke_ = nullptr;
    }
    cached_factory_ = nullptr;
#endif
  }

 private:
  checkbox::CheckboxPaintState state_;
#if defined(_WIN32)
  ID2D1Factory* cached_factory_ = nullptr;
  ID2D1StrokeStyle* round_stroke_ = nullptr;
#endif
};

}  // namespace

std::unique_ptr<nv::win::WinPaintComponent> make_checkbox_paint_component() {
  return std::make_unique<WinCheckboxPaintComponent>();
}

}  // namespace nv::checkbox_windows
