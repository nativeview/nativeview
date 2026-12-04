// `nve.progress` Windows `PaintComponent` plugin: portable snapshot preparation + Direct2D rounded
// track and progress bar painting under `#if defined(_WIN32)`.
#include <nve/progress/windows/progress_paint_component.hpp>

#include <cmath>

namespace nve::progress_windows {

#if defined(_WIN32)
bool render_progress_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, const D2D1_RECT_F& bounds,
                            const progress::ProgressEntry& entry, int64_t now_epoch_s) noexcept {
  if (rt == nullptr || brush == nullptr || !std::isfinite(bounds.left) || !std::isfinite(bounds.top)) return false;
  const float w = bounds.right - bounds.left;
  const float h = bounds.bottom - bounds.top;
  const std::optional<progress::ProgressBarGeometry> geom = progress::compute_geometry(entry, w, h, now_epoch_s);
  if (!geom) return false;

  const auto to_d2d = [](host::Rgba c) noexcept {
    return D2D1::ColorF(c.r() / 255.0f, c.g() / 255.0f, c.b() / 255.0f, c.a() / 255.0f);
  };

  D2D1::Matrix3x2F prev = D2D1::Matrix3x2F::Identity();
  rt->GetTransform(&prev);
  rt->PushAxisAlignedClip(bounds, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
  rt->SetTransform(D2D1::Matrix3x2F::Translation(bounds.left, bounds.top) * prev);

  const D2D1_RECT_F track_r = D2D1::RectF(0.0f, geom->bar_y, w, geom->bar_y + geom->bar_h);
  brush->SetColor(to_d2d(geom->track));
  rt->FillRoundedRectangle(D2D1::RoundedRect(track_r, geom->radius, geom->radius), brush);

  if (geom->has_segment && geom->seg_w > 0.0f) {
    rt->PushAxisAlignedClip(track_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    brush->SetColor(to_d2d(geom->fg));
    rt->FillRoundedRectangle(
        D2D1::RoundedRect(D2D1::RectF(geom->seg_x, geom->bar_y, geom->seg_x + geom->seg_w, geom->bar_y + geom->bar_h),
                          geom->radius, geom->radius),
        brush);
    rt->PopAxisAlignedClip();
  }

  rt->SetTransform(prev);
  rt->PopAxisAlignedClip();
  return true;
}
#endif

namespace {

class WinProgressPaintComponent final : public nve::win::WinPaintComponent {
 public:
  [[nodiscard]] uint64_t table_key() const noexcept override { return NVE_TABLE_PROGRESS_DESC.key; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables&, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t>, host::ResourceBinder&, host::ResourceLookup,
                     host::PaintInvalidator invalidator, bool full) override {
    state_.prepare_batch(scene, table, dirty_owners, detached_owners, invalidator, full);
  }

  bool paint(nve::win::WinPaintContext& ctx, uint32_t node_id, const NveLayoutRect& content_rect) override {
#if defined(_WIN32)
    const progress::ProgressEntry* e = state_.find(node_id);
    if (e == nullptr) return false;
    const D2D1_RECT_F bounds = D2D1::RectF(content_rect.x, content_rect.y, content_rect.x + content_rect.width,
                                           content_rect.y + content_rect.height);
    return render_progress_to_d2d(ctx.rt, ctx.brush, bounds, *e, host::current_epoch_seconds());
#else
    (void)ctx;
    (void)node_id;
    (void)content_rect;
    return false;
#endif
  }

  void clear() noexcept override { state_.clear(); }

 private:
  progress::ProgressPaintState state_;
};

}  // namespace

std::unique_ptr<nve::win::WinPaintComponent> make_progress_paint_component() {
  return std::make_unique<WinProgressPaintComponent>();
}

}  // namespace nve::progress_windows
