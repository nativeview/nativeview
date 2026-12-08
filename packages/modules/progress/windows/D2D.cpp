// `nv.progress` Windows `PaintComponent` plugin: portable snapshot preparation + Direct2D rounded
// track and progress bar painting under `#if defined(_WIN32)`.
#include <nv/progress/state.hpp>
#include <nv/progress/windows/paint_component.hpp>

#include <algorithm>
#include <cmath>

namespace nv::progress_windows {

#if defined(_WIN32)
namespace {

template <class T>
struct ComGuard {
  T* p = nullptr;
  ~ComGuard() noexcept { if (p != nullptr) p->Release(); }
  [[nodiscard]] T** put() noexcept {
    if (p != nullptr) { p->Release(); p = nullptr; }
    return &p;
  }
};

bool paint_progress_d2d_impl(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, ID2D1Factory* factory,
                             const D2D1_RECT_F& bounds, const progress::ProgressEntry& entry,
                             int64_t now_epoch_s) noexcept {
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
  const D2D1_ROUNDED_RECT track_rr = D2D1::RoundedRect(track_r, geom->radius, geom->radius);
  brush->SetColor(to_d2d(geom->track));
  rt->FillRoundedRectangle(track_rr, brush);

  if (geom->has_segment && geom->seg_w > 0.0f) {
    const float fill_r = std::min(geom->radius, geom->seg_w * 0.5f);
    const D2D1_ROUNDED_RECT fill_rr = D2D1::RoundedRect(
        D2D1::RectF(geom->seg_x, geom->bar_y, geom->seg_x + geom->seg_w, geom->bar_y + geom->bar_h), fill_r, fill_r);
    ComGuard<ID2D1RoundedRectangleGeometry> mask;
    ComGuard<ID2D1Layer> layer;
    if (factory != nullptr && SUCCEEDED(factory->CreateRoundedRectangleGeometry(track_rr, mask.put())) &&
        SUCCEEDED(rt->CreateLayer(nullptr, layer.put()))) {
      rt->PushLayer(D2D1::LayerParameters(track_r, mask.p, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                                          D2D1::IdentityMatrix(), 1.0f, nullptr, D2D1_LAYER_OPTIONS_NONE),
                    layer.p);
      brush->SetColor(to_d2d(geom->fg));
      rt->FillRoundedRectangle(fill_rr, brush);
      rt->PopLayer();
    } else {
      rt->PushAxisAlignedClip(track_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
      brush->SetColor(to_d2d(geom->fg));
      rt->FillRoundedRectangle(fill_rr, brush);
      rt->PopAxisAlignedClip();
    }
  }

  rt->SetTransform(prev);
  rt->PopAxisAlignedClip();
  return true;
}

}  // namespace

bool render_progress_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, const D2D1_RECT_F& bounds,
                            const progress::ProgressEntry& entry, int64_t now_epoch_s) noexcept {
  return paint_progress_d2d_impl(rt, brush, nullptr, bounds, entry, now_epoch_s);
}
#endif

namespace {

class WinProgressPaintComponent final : public nv::win::WinPaintComponent {
 public:
  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_PROGRESS_DESC.key; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::progress::measure_progress_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool has_live_paint() const noexcept override { return state_.has_live_nodes(); }
  void invalidate_live_nodes(host::PaintInvalidator invalidator) noexcept override {
    state_.invalidate_live_nodes(invalidator);
  }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t>, host::ResourceBinder&, host::ResourceLookup,
                     host::PaintInvalidator invalidator, bool full) override {
    state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners, invalidator, full);
  }

  bool paint(nv::win::WinPaintContext& ctx, uint32_t node_id, const NvLayoutRect& content_rect) override {
#if defined(_WIN32)
    if (ctx.native_overlay_active || state_.is_deferred(node_id)) return false;
    const progress::ProgressEntry* e = state_.find(node_id);
    if (e == nullptr) return false;
    const D2D1_RECT_F bounds = D2D1::RectF(content_rect.x, content_rect.y, content_rect.x + content_rect.width,
                                           content_rect.y + content_rect.height);
    return paint_progress_d2d_impl(ctx.rt, ctx.brush, ctx.factory, bounds, *e, host::current_epoch_seconds());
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

std::unique_ptr<nv::win::WinPaintComponent> make_progress_paint_component() {
  return std::make_unique<WinProgressPaintComponent>();
}

}  // namespace nv::progress_windows
