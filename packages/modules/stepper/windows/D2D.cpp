// `nv.stepper` Windows `PaintComponent` plugin: portable snapshot preparation + single-layer
// Direct2D rounded split pill (`− | +`), vertical center divider, and RTL-aware minus/plus glyphs
// under `#if defined(_WIN32)`.
#include <nv/stepper/windows/paint_component.hpp>

#if defined(_WIN32)
#include <nv/win_d2d_helpers.hpp>
#endif

#include <algorithm>
#include <cmath>

namespace nv::stepper_windows {

#if defined(_WIN32)
namespace {

bool paint_stepper_d2d_impl(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, const D2D1_RECT_F& bounds,
                            const stepper::StepperEntry& entry, ID2D1StrokeStyle* round_stroke) noexcept {
  if (rt == nullptr || brush == nullptr || !std::isfinite(bounds.left) || !std::isfinite(bounds.top)) return false;
  const float w = bounds.right - bounds.left;
  const float h = bounds.bottom - bounds.top;
  const auto geom = stepper::compute_stepper_geometry(entry, w, h);
  if (!geom) return false;

  D2D1::Matrix3x2F prev = D2D1::Matrix3x2F::Identity();
  rt->GetTransform(&prev);
  rt->PushAxisAlignedClip(bounds, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
  rt->SetTransform(D2D1::Matrix3x2F::Translation(bounds.left, bounds.top) * prev);

  {
    const nv::win_d2d::D2DOpacityLayerGuard layer_guard(
        rt, D2D1::RectF(0.0f, 0.0f, geom->width, geom->height), geom->disabled_layer_alpha);

    if (geom->draw_surface && geom->surface_color.a() > 0u) {
      brush->SetColor(nv::win_d2d::to_d2d_color(geom->surface_color));
      rt->FillRoundedRectangle(
          D2D1::RoundedRect(D2D1::RectF(0.0f, 0.0f, geom->width, geom->height), geom->radius, geom->radius), brush);
    }

    if (geom->draw_border && geom->border_width > 0.0f && geom->border_color.a() > 0u) {
      const float half = geom->border_width * 0.5f;
      const float ir = (std::max)(0.0f, geom->radius - half);
      brush->SetColor(nv::win_d2d::to_d2d_color(geom->border_color));
      rt->DrawRoundedRectangle(
          D2D1::RoundedRect(D2D1::RectF(half, half, (std::max)(half, geom->width - half),
                                        (std::max)(half, geom->height - half)),
                            ir, ir),
          brush, geom->border_width);
    }

    if (geom->draw_divider && geom->divider_color.a() > 0u) {
      brush->SetColor(nv::win_d2d::to_d2d_color(geom->divider_color));
      rt->DrawLine(D2D1::Point2F(geom->mid_x, geom->div_y0), D2D1::Point2F(geom->mid_x, geom->div_y1), brush,
                   geom->border_width);
    }

    if (geom->dec_color.a() > 0u) {
      brush->SetColor(nv::win_d2d::to_d2d_color(geom->dec_color));
      rt->DrawLine(D2D1::Point2F(geom->dec_cx - geom->arm, geom->cy), D2D1::Point2F(geom->dec_cx + geom->arm, geom->cy),
                   brush, geom->glyph_stroke_w, round_stroke);
    }

    if (geom->inc_color.a() > 0u) {
      brush->SetColor(nv::win_d2d::to_d2d_color(geom->inc_color));
      rt->DrawLine(D2D1::Point2F(geom->inc_cx - geom->arm, geom->cy), D2D1::Point2F(geom->inc_cx + geom->arm, geom->cy),
                   brush, geom->glyph_stroke_w, round_stroke);
      rt->DrawLine(D2D1::Point2F(geom->inc_cx, geom->cy - geom->arm), D2D1::Point2F(geom->inc_cx, geom->cy + geom->arm),
                   brush, geom->glyph_stroke_w, round_stroke);
    }
  }

  rt->SetTransform(prev);
  rt->PopAxisAlignedClip();
  return true;
}

}  // namespace

bool render_stepper_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, const D2D1_RECT_F& bounds,
                           const stepper::StepperEntry& entry, ID2D1StrokeStyle* round_stroke) noexcept {
  return paint_stepper_d2d_impl(rt, brush, bounds, entry, round_stroke);
}
#endif

namespace {

class WinStepperPaintComponent final : public nv::win::WinPaintComponent {
 public:
  ~WinStepperPaintComponent() override { prune_resources(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_STEPPER_DESC.key; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::stepper::measure_stepper_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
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
    const stepper::StepperEntry* e = state_.find(node_id);
    if (e == nullptr) return false;
    ensure_round_stroke(ctx.factory);
    const D2D1_RECT_F bounds = D2D1::RectF(content_rect.x, content_rect.y, content_rect.x + content_rect.width,
                                           content_rect.y + content_rect.height);
    return paint_stepper_d2d_impl(ctx.rt, ctx.brush, bounds, *e, round_stroke_);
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
#if defined(_WIN32)
  void ensure_round_stroke(ID2D1Factory* factory) noexcept {
    if (factory == cached_factory_) return;
    prune_resources();
    cached_factory_ = factory;
    if (cached_factory_ != nullptr) {
      const D2D1_STROKE_STYLE_PROPERTIES props = D2D1::StrokeStyleProperties(
          D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_LINE_JOIN_ROUND);
      (void)cached_factory_->CreateStrokeStyle(&props, nullptr, 0u, &round_stroke_);
    }
  }
#endif

  stepper::StepperPaintState state_;
#if defined(_WIN32)
  ID2D1Factory* cached_factory_ = nullptr;
  ID2D1StrokeStyle* round_stroke_ = nullptr;
#endif
};

}  // namespace

std::unique_ptr<nv::win::WinPaintComponent> make_stepper_paint_component() {
  return std::make_unique<WinStepperPaintComponent>();
}

}  // namespace nv::stepper_windows
