// `nv.time_picker` Windows `PaintComponent` plugin: portable snapshot preparation + single-layer
// Direct2D trigger box, DirectWrite 12h/24h time or placeholder text, and vector clock glyph
// under `#if defined(_WIN32)`.
#include <nv/time_picker/windows/paint_component.hpp>

#if defined(_WIN32)
#include <nv/win_d2d_helpers.hpp>
#endif

#include <cmath>

namespace nv::time_picker_windows {

#if defined(_WIN32)
namespace {

bool paint_time_picker_d2d_impl(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, IDWriteFactory* dwrite,
                                nv::win_d2d::DWriteLineFormatCache& formats, const D2D1_RECT_F& bounds,
                                const time_picker::TimePickerEntry& entry,
                                ID2D1StrokeStyle* round_stroke) noexcept {
  if (rt == nullptr || brush == nullptr || !std::isfinite(bounds.left) || !std::isfinite(bounds.top)) return false;
  const float w = bounds.right - bounds.left;
  const float h = bounds.bottom - bounds.top;
  const auto geom = time_picker::compute_time_picker_geometry(entry, w, h);
  if (!geom) return false;

  char disp_buf[11]{};
  const auto formatted =
      time_picker::format_display_time(entry.value, entry.use_24h, time_picker::shows_seconds(entry.step_seconds), disp_buf);
  const std::string_view display_text = formatted.has_value() ? *formatted : std::string_view(entry.placeholder);

  D2D1::Matrix3x2F prev = D2D1::Matrix3x2F::Identity();
  rt->GetTransform(&prev);
  rt->PushAxisAlignedClip(bounds, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
  rt->SetTransform(D2D1::Matrix3x2F::Translation(bounds.left, bounds.top) * prev);

  {
    const nv::win_d2d::D2DOpacityLayerGuard layer_guard(
        rt, D2D1::RectF(0.0f, 0.0f, geom->box.width, geom->box.height), geom->box.disabled_layer_alpha);
    nv::win_d2d::paint_trigger_box_base_d2d(rt, brush, dwrite, formats, geom->box, display_text,
                                            entry.style.font_size.value_or(14.0f),
                                            entry.style.font_weight.value_or(400u), entry.rtl, entry.style.font_family);

    if (geom->draw_icon && geom->box.icon_color.a() > 0u) {
      brush->SetColor(nv::win_d2d::to_d2d_color(geom->box.icon_color));
      rt->DrawEllipse(
          D2D1::Ellipse(D2D1::Point2F(geom->clock_cx, geom->clock_cy), geom->clock_ring_radius, geom->clock_ring_radius),
          brush, geom->clock_stroke_w, round_stroke);
      rt->DrawLine(D2D1::Point2F(geom->clock_cx, geom->clock_cy), D2D1::Point2F(geom->min_hand_x, geom->min_hand_y),
                   brush, geom->clock_stroke_w, round_stroke);
      rt->DrawLine(D2D1::Point2F(geom->clock_cx, geom->clock_cy), D2D1::Point2F(geom->hour_hand_x, geom->hour_hand_y),
                   brush, geom->clock_stroke_w, round_stroke);
    }
  }

  rt->SetTransform(prev);
  rt->PopAxisAlignedClip();
  return true;
}

}  // namespace

bool render_time_picker_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, const D2D1_RECT_F& bounds,
                               const time_picker::TimePickerEntry& entry, ID2D1StrokeStyle* round_stroke) noexcept {
  IDWriteFactory* dwrite = nullptr;
  (void)::DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, __uuidof(IDWriteFactory),
                              reinterpret_cast<IUnknown**>(&dwrite));
  nv::win_d2d::DWriteLineFormatCache local_formats;
  const bool ok = paint_time_picker_d2d_impl(rt, brush, dwrite, local_formats, bounds, entry, round_stroke);
  if (dwrite != nullptr) dwrite->Release();
  return ok;
}
#endif

namespace {

class WinTimePickerPaintComponent final : public nv::win::WinPaintComponent {
 public:
  ~WinTimePickerPaintComponent() override { prune_resources(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_TIME_PICKER_DESC.key; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::time_picker::measure_time_picker_leaf(input, out_w, out_h);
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
    const time_picker::TimePickerEntry* e = state_.find(node_id);
    if (e == nullptr) return false;
    res_.ensure(ctx.factory);
    const D2D1_RECT_F bounds = D2D1::RectF(content_rect.x, content_rect.y, content_rect.x + content_rect.width,
                                           content_rect.y + content_rect.height);
    return paint_time_picker_d2d_impl(ctx.rt, ctx.brush, res_.dwrite, res_.formats, bounds, *e, res_.round_stroke);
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
  time_picker::TimePickerPaintState state_;
#if defined(_WIN32)
  nv::win_d2d::D2DControlResources res_;
#endif
};

}  // namespace

std::unique_ptr<nv::win::WinPaintComponent> make_time_picker_paint_component() {
  return std::make_unique<WinTimePickerPaintComponent>();
}

}  // namespace nv::time_picker_windows
