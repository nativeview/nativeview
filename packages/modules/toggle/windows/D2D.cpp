// `nv.toggle` Windows `PaintComponent` plugin: portable snapshot preparation + Direct2D capsule
// track and thumb painting under `#if defined(_WIN32)`.
#include <nv/toggle/state.hpp>
#include <nv/toggle/windows/paint_component.hpp>

#include <cmath>

namespace nv::toggle_windows {

#if defined(_WIN32)
bool render_toggle_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, const D2D1_RECT_F& bounds,
                          const toggle::ToggleEntry& entry) noexcept {
  if (rt == nullptr || brush == nullptr || !std::isfinite(bounds.left) || !std::isfinite(bounds.top)) return false;
  const float w = bounds.right - bounds.left;
  const float h = bounds.bottom - bounds.top;
  const std::optional<toggle::ToggleGeometry> geom = toggle::compute_geometry(entry, w, h);
  if (!geom) return false;

  const auto to_d2d = [](host::Rgba c) noexcept {
    return D2D1::ColorF(c.r() / 255.0f, c.g() / 255.0f, c.b() / 255.0f, c.a() / 255.0f);
  };

  D2D1::Matrix3x2F prev = D2D1::Matrix3x2F::Identity();
  rt->GetTransform(&prev);
  rt->PushAxisAlignedClip(bounds, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
  rt->SetTransform(D2D1::Matrix3x2F::Translation(bounds.left, bounds.top) * prev);

  brush->SetColor(to_d2d(geom->track_color));
  rt->FillRoundedRectangle(
      D2D1::RoundedRect(D2D1::RectF(geom->track_x, geom->track_y, geom->track_x + geom->track_w,
                                    geom->track_y + geom->track_h),
                        geom->radius, geom->radius),
      brush);

  brush->SetColor(to_d2d(geom->thumb_color));
  rt->FillEllipse(D2D1::Ellipse(D2D1::Point2F(geom->thumb_cx, geom->thumb_cy), geom->thumb_r, geom->thumb_r), brush);

  rt->SetTransform(prev);
  rt->PopAxisAlignedClip();
  return true;
}
#endif

namespace {

class WinTogglePaintComponent final : public nv::win::WinPaintComponent {
 public:
  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_TOGGLE_DESC.key; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::toggle::measure_toggle_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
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
    const toggle::ToggleEntry* e = state_.find(node_id);
    if (e == nullptr) return false;
    const D2D1_RECT_F bounds = D2D1::RectF(content_rect.x, content_rect.y, content_rect.x + content_rect.width,
                                           content_rect.y + content_rect.height);
    return render_toggle_to_d2d(ctx.rt, ctx.brush, bounds, *e);
#else
    (void)ctx;
    (void)node_id;
    (void)content_rect;
    return false;
#endif
  }

  void clear() noexcept override { state_.clear(); }

 private:
  toggle::TogglePaintState state_;
};

}  // namespace

std::unique_ptr<nv::win::WinPaintComponent> make_toggle_paint_component() {
  return std::make_unique<WinTogglePaintComponent>();
}

}  // namespace nv::toggle_windows
