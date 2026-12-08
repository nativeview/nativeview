// `nv.select` Windows `PaintComponent` plugin: portable snapshot preparation + Direct2D trigger
// box, DirectWrite display text, and `ID2D1PathGeometry` chevron painting under `#if defined(_WIN32)`.
#include <nv/select/windows/paint_component.hpp>

#if defined(_WIN32)
#include <nv/win_d2d_helpers.hpp>
#endif

#include <cmath>

namespace nv::select_windows {

#if defined(_WIN32)
namespace {

bool paint_select_d2d_impl(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, IDWriteFactory* dwrite,
                           nv::win_d2d::DWriteLineFormatCache& formats, const D2D1_RECT_F& bounds,
                           const select::SelectEntry& entry, ID2D1Factory* factory,
                           ID2D1StrokeStyle* round_stroke) noexcept {
  if (rt == nullptr || brush == nullptr || !std::isfinite(bounds.left) || !std::isfinite(bounds.top)) return false;
  const float w = bounds.right - bounds.left;
  const float h = bounds.bottom - bounds.top;
  const auto geom = select::compute_select_geometry(entry, w, h);
  if (!geom) return false;

  D2D1::Matrix3x2F prev = D2D1::Matrix3x2F::Identity();
  rt->GetTransform(&prev);
  rt->PushAxisAlignedClip(bounds, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
  rt->SetTransform(D2D1::Matrix3x2F::Translation(bounds.left, bounds.top) * prev);

  {
    const nv::win_d2d::D2DOpacityLayerGuard layer_guard(
        rt, D2D1::RectF(0.0f, 0.0f, geom->box.width, geom->box.height), geom->box.disabled_layer_alpha);
    nv::win_d2d::paint_trigger_box_base_d2d(rt, brush, dwrite, formats, geom->box, entry.display_text,
                                            entry.style.font_size.value_or(14.0f),
                                            entry.style.font_weight.value_or(400u), entry.rtl, entry.style.font_family);

    if (geom->draw_chevron && geom->box.icon_color.a() > 0u) {
      brush->SetColor(nv::win_d2d::to_d2d_color(geom->box.icon_color));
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
              rt->DrawGeometry(path, brush, geom->chevron_stroke_width, round_stroke);
              drew_path = true;
            }
            sink->Release();
          }
          path->Release();
        }
      }
      if (!drew_path) {
        rt->DrawLine(D2D1::Point2F(geom->p0x, geom->p0y), D2D1::Point2F(geom->p1x, geom->p1y), brush,
                     geom->chevron_stroke_width, round_stroke);
        rt->DrawLine(D2D1::Point2F(geom->p1x, geom->p1y), D2D1::Point2F(geom->p2x, geom->p2y), brush,
                     geom->chevron_stroke_width, round_stroke);
      }
    }
  }

  rt->SetTransform(prev);
  rt->PopAxisAlignedClip();
  return true;
}

}  // namespace

bool render_select_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, const D2D1_RECT_F& bounds,
                          const select::SelectEntry& entry, ID2D1Factory* factory,
                          ID2D1StrokeStyle* round_stroke) noexcept {
  IDWriteFactory* dwrite = nullptr;
  (void)::DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, __uuidof(IDWriteFactory),
                              reinterpret_cast<IUnknown**>(&dwrite));
  nv::win_d2d::DWriteLineFormatCache local_formats;
  const bool ok = paint_select_d2d_impl(rt, brush, dwrite, local_formats, bounds, entry, factory, round_stroke);
  if (dwrite != nullptr) dwrite->Release();
  return ok;
}
#endif

namespace {

class WinSelectPaintComponent final : public nv::win::WinPaintComponent {
 public:
  ~WinSelectPaintComponent() override { prune_resources(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_SELECT_DESC.key; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::select::measure_select_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full) override {
    state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                         invalidator, full);
  }

  bool paint(nv::win::WinPaintContext& ctx, uint32_t node_id, const NvLayoutRect& content_rect) override {
#if defined(_WIN32)
    if (ctx.native_overlay_active) return false;
    const select::SelectEntry* e = state_.find(node_id);
    if (e == nullptr) return false;
    res_.ensure(ctx.factory);
    const D2D1_RECT_F bounds = D2D1::RectF(content_rect.x, content_rect.y, content_rect.x + content_rect.width,
                                           content_rect.y + content_rect.height);
    return paint_select_d2d_impl(ctx.rt, ctx.brush, res_.dwrite, res_.formats, bounds, *e, ctx.factory,
                                 res_.round_stroke);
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
    res_.reset();
#endif
  }

 private:
  select::SelectPaintState state_;
#if defined(_WIN32)
  nv::win_d2d::D2DControlResources res_;
#endif
};

}  // namespace

std::unique_ptr<nv::win::WinPaintComponent> make_select_paint_component() {
  return std::make_unique<WinSelectPaintComponent>();
}

}  // namespace nv::select_windows
