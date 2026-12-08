// `nv.color_picker` Windows `PaintComponent` plugin: portable snapshot preparation + single-layer
// Direct2D surface, border, rounded-clipped alpha checkerboard (`alpha < 255`), swatch fill, and
// optional DirectWrite monospace hex readout under `#if defined(_WIN32)`.
#include <nv/color_picker/windows/paint_component.hpp>

#if defined(_WIN32)
#include <nv/win_d2d_helpers.hpp>
#endif

#include <algorithm>
#include <cmath>

namespace nv::color_picker_windows {

#if defined(_WIN32)
namespace {

void paint_checkerboard_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, ID2D1Factory* factory,
                            const D2D1_RECT_F& rect, float radius, float tile, host::Rgba light,
                            host::Rgba dark) noexcept {
  ID2D1RoundedRectangleGeometry* clip_geom = nullptr;
  ID2D1Layer* clip_layer = nullptr;
  bool pushed_layer = false;
  if (factory != nullptr && radius > 0.0f) {
    const D2D1_ROUNDED_RECT rr = D2D1::RoundedRect(rect, radius, radius);
    if (SUCCEEDED(factory->CreateRoundedRectangleGeometry(&rr, &clip_geom)) && clip_geom != nullptr) {
      if (SUCCEEDED(rt->CreateLayer(nullptr, &clip_layer)) && clip_layer != nullptr) {
        const D2D1_LAYER_PARAMETERS params =
            D2D1::LayerParameters(rect, clip_geom, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        rt->PushLayer(&params, clip_layer);
        pushed_layer = true;
      }
    }
  }
  if (!pushed_layer) {
    rt->PushAxisAlignedClip(rect, D2D1_ANTIALIAS_MODE_ALIASED);
  }

  brush->SetColor(nv::win_d2d::to_d2d_color(light));
  rt->FillRectangle(rect, brush);
  brush->SetColor(nv::win_d2d::to_d2d_color(dark));

  const float safe_tile = (std::max)(2.0f, tile);
  const float w = rect.right - rect.left;
  const float h = rect.bottom - rect.top;
  const int cols = (std::max)(0, static_cast<int>(std::ceil(w / safe_tile)));
  const int rows = (std::max)(0, static_cast<int>(std::ceil(h / safe_tile)));
  for (int r = 0; r < rows; ++r) {
    const float y = rect.top + static_cast<float>(r) * safe_tile;
    for (int c = 0; c < cols; ++c) {
      if (((r + c) & 1) == 1) {
        const float x = rect.left + static_cast<float>(c) * safe_tile;
        rt->FillRectangle(D2D1::RectF(x, y, x + safe_tile, y + safe_tile), brush);
      }
    }
  }

  if (pushed_layer) {
    rt->PopLayer();
  } else {
    rt->PopAxisAlignedClip();
  }
  if (clip_layer != nullptr) clip_layer->Release();
  if (clip_geom != nullptr) clip_geom->Release();
}

bool paint_color_picker_d2d_impl(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, IDWriteFactory* dwrite,
                                 nv::win_d2d::DWriteLineFormatCache& formats, const D2D1_RECT_F& bounds,
                                 const color_picker::ColorPickerEntry& entry, ID2D1Factory* factory) noexcept {
  if (rt == nullptr || brush == nullptr || !std::isfinite(bounds.left) || !std::isfinite(bounds.top)) return false;
  const float w = bounds.right - bounds.left;
  const float h = bounds.bottom - bounds.top;
  const auto geom = color_picker::compute_color_picker_geometry(entry, w, h);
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

    if (geom->swatch_w > 0.0f && geom->swatch_h > 0.0f) {
      const D2D1_RECT_F swatch_rect =
          D2D1::RectF(geom->swatch_x, geom->swatch_y, geom->swatch_x + geom->swatch_w, geom->swatch_y + geom->swatch_h);
      if (geom->draw_checkerboard) {
        paint_checkerboard_d2d(rt, brush, factory, swatch_rect, geom->swatch_radius, geom->checker_size,
                               geom->checker_light, geom->checker_dark);
      }
      if (geom->swatch_color.a() > 0u) {
        brush->SetColor(nv::win_d2d::to_d2d_color(geom->swatch_color));
        rt->FillRoundedRectangle(D2D1::RoundedRect(swatch_rect, geom->swatch_radius, geom->swatch_radius), brush);
      }
      if (geom->inner_border_color.a() > 0u) {
        const float ir = (std::max)(0.0f, geom->swatch_radius - 0.5f);
        brush->SetColor(nv::win_d2d::to_d2d_color(geom->inner_border_color));
        rt->DrawRoundedRectangle(
            D2D1::RoundedRect(D2D1::RectF(swatch_rect.left + 0.5f, swatch_rect.top + 0.5f,
                                          (std::max)(swatch_rect.left + 0.5f, swatch_rect.right - 0.5f),
                                          (std::max)(swatch_rect.top + 0.5f, swatch_rect.bottom - 0.5f)),
                              ir, ir),
            brush, 1.0f);
      }
    }

    if (geom->show_hex && geom->text_right > geom->text_left && geom->text_color.a() > 0u && dwrite != nullptr) {
      char rgb_buf[7]{};
      char rgba_buf[9]{};
      const std::string_view hex =
          (entry.supports_alpha && geom->swatch_color.a() < 255u)
              ? color_picker::format_hex_rgba(geom->swatch_color, rgba_buf)
              : color_picker::format_hex_rgb(geom->swatch_color, rgb_buf);
      const std::wstring wide = host::utf8_to_wstring_lossy(hex);
      if (!wide.empty()) {
        const float fs = entry.style.font_size.value_or(12.0f);
        const auto weight = static_cast<DWRITE_FONT_WEIGHT>(
            std::clamp<int>(entry.style.font_weight.value_or(500u), 100, 950));
        const DWRITE_TEXT_ALIGNMENT align = entry.rtl ? DWRITE_TEXT_ALIGNMENT_TRAILING : DWRITE_TEXT_ALIGNMENT_LEADING;
        const std::string_view family =
            entry.style.font_family.empty() ? std::string_view("Consolas") : std::string_view(entry.style.font_family);
        if (IDWriteTextFormat* fmt = formats.get(dwrite, fs, weight, align, family)) {
          const D2D1_RECT_F tr = D2D1::RectF(geom->text_left, 0.0f, geom->text_right, geom->height);
          rt->PushAxisAlignedClip(tr, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
          brush->SetColor(nv::win_d2d::to_d2d_color(geom->text_color));
          rt->DrawText(wide.c_str(), static_cast<UINT32>(wide.size()), fmt, tr, brush);
          rt->PopAxisAlignedClip();
        }
      }
    }
  }

  rt->SetTransform(prev);
  rt->PopAxisAlignedClip();
  return true;
}

}  // namespace

bool d2d_color_picker(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, const D2D1_RECT_F& bounds,
                      const color_picker::ColorPickerEntry& entry, ID2D1Factory* factory) noexcept {
  IDWriteFactory* dwrite = nullptr;
  (void)::DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, __uuidof(IDWriteFactory),
                              reinterpret_cast<IUnknown**>(&dwrite));
  nv::win_d2d::DWriteLineFormatCache local_formats;
  const bool ok = paint_color_picker_d2d_impl(rt, brush, dwrite, local_formats, bounds, entry, factory);
  if (dwrite != nullptr) dwrite->Release();
  return ok;
}
#endif

namespace {

class WinColorPickerPaintComponent final : public nv::win::WinPaintComponent {
 public:
  ~WinColorPickerPaintComponent() override { prune_resources(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_COLOR_PICKER_DESC.key; }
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
    const color_picker::ColorPickerEntry* e = state_.find(node_id);
    if (e == nullptr) return false;
    res_.ensure(ctx.factory);
    const D2D1_RECT_F bounds = D2D1::RectF(content_rect.x, content_rect.y, content_rect.x + content_rect.width,
                                           content_rect.y + content_rect.height);
    return paint_color_picker_d2d_impl(ctx.rt, ctx.brush, res_.dwrite, res_.formats, bounds, *e, ctx.factory);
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
  color_picker::ColorPickerPaintState state_;
#if defined(_WIN32)
  nv::win_d2d::D2DControlResources res_;
#endif
};

}  // namespace

std::unique_ptr<nv::win::WinPaintComponent> make_color_picker_paint_component() {
  return std::make_unique<WinColorPickerPaintComponent>();
}

}  // namespace nv::color_picker_windows
