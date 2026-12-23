// `nv.slider` Windows `PaintComponent` plugin: portable snapshot preparation + Direct2D slider rail
// and circular thumb painting under `#if defined(_WIN32)`.
#include <nv/slider/windows/paint_component.hpp>

#include <algorithm>
#include <cmath>

namespace nv::slider_windows {

#if defined(_WIN32)
bool render_slider_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, const D2D1_RECT_F& bounds,
                          const slider::SliderEntry& entry) noexcept {
  if (rt == nullptr || brush == nullptr || !std::isfinite(bounds.left) || !std::isfinite(bounds.top)) return false;
  const float w = bounds.right - bounds.left;
  const float h = bounds.bottom - bounds.top;
  const auto geom = slider::compute_slider_geometry(entry, w, h);
  if (!geom) return false;

  const auto to_d2d = [](host::Rgba c) noexcept {
    return D2D1::ColorF(c.r() / 255.0f, c.g() / 255.0f, c.b() / 255.0f, c.a() / 255.0f);
  };

  D2D1::Matrix3x2F prev = D2D1::Matrix3x2F::Identity();
  rt->GetTransform(&prev);
  rt->PushAxisAlignedClip(bounds, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
  rt->SetTransform(D2D1::Matrix3x2F::Translation(bounds.left, bounds.top) * prev);

  if (geom->draw_inactive) {
    brush->SetColor(to_d2d(geom->track_color));
    rt->FillRoundedRectangle(
        D2D1::RoundedRect(D2D1::RectF(geom->inactive_x, geom->inactive_y, geom->inactive_x + geom->inactive_w,
                                      geom->inactive_y + geom->inactive_h),
                          geom->rail_radius, geom->rail_radius),
        brush);
  }
  if (geom->draw_fill) {
    const float fill_r = entry.is_fluid()
                             ? std::min({geom->rail_radius, geom->fill_w * 0.5f, geom->fill_h * 0.5f})
                             : geom->rail_radius;
    brush->SetColor(to_d2d(geom->fill_color));
    rt->FillRoundedRectangle(
        D2D1::RoundedRect(D2D1::RectF(geom->fill_x, geom->fill_y, geom->fill_x + geom->fill_w,
                                      geom->fill_y + geom->fill_h),
                          fill_r, fill_r),
        brush);
  }
  if (entry.tick_count >= 2u && geom->tick_radius > 0.0f) {
    brush->SetColor(to_d2d(geom->tick_color));
    const uint16_t count = std::min(entry.tick_count, slider::policy_max_rendered_ticks());
    for (uint16_t i = 0u; i < count; ++i) {
      const auto [tx, ty] = slider::slider_tick_center(entry, *geom, i, count);
      rt->FillEllipse(D2D1::Ellipse(D2D1::Point2F(tx, ty), geom->tick_radius, geom->tick_radius), brush);
    }
  }
  if (geom->draw_thumb) {
    brush->SetColor(to_d2d(geom->thumb_color));
    rt->FillEllipse(D2D1::Ellipse(D2D1::Point2F(geom->thumb_cx, geom->thumb_cy), geom->thumb_r, geom->thumb_r), brush);
    if (geom->draw_thumb_border) {
      const float sr = std::max(0.5f, geom->thumb_r - 0.5f);
      brush->SetColor(to_d2d(geom->thumb_border_color));
      rt->DrawEllipse(D2D1::Ellipse(D2D1::Point2F(geom->thumb_cx, geom->thumb_cy), sr, sr), brush, 1.0f);
    }
  }

  rt->SetTransform(prev);
  rt->PopAxisAlignedClip();
  return true;
}
#endif

namespace {

class WinSliderPaintComponent final : public nv::win::WinPaintComponent {
 public:
  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_SLIDER_DESC.key; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::slider::measure_slider_leaf(input, out_w, out_h);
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
    const slider::SliderEntry* e = state_.find(node_id);
    if (e == nullptr) return false;
    const D2D1_RECT_F bounds = D2D1::RectF(content_rect.x, content_rect.y, content_rect.x + content_rect.width,
                                           content_rect.y + content_rect.height);
    return render_slider_to_d2d(ctx.rt, ctx.brush, bounds, *e);
#else
    (void)ctx;
    (void)node_id;
    (void)content_rect;
    return false;
#endif
  }

  void clear() noexcept override { state_.clear(); }

 private:
  slider::SliderPaintState state_;
};

}  // namespace

std::unique_ptr<nv::win::WinPaintComponent> make_slider_paint_component() {
  return std::make_unique<WinSliderPaintComponent>();
}

}  // namespace nv::slider_windows
