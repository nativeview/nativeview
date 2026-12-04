// `nve.chart` Windows `PaintComponent` plugin: portable snapshot preparation + Direct2D/DirectWrite
// chart painting through `nve::charts::draw_chart` under `#if defined(_WIN32)`.
#include <nve/charts/chart_layout.hpp>
#include <nve/charts/windows/charts_paint_component.hpp>

#include <algorithm>
#include <cmath>

#if defined(_WIN32)
#include <dwrite.h>
#include <nve/host/utf16.hpp>
#endif

namespace nve::charts_windows {

#if defined(_WIN32)
namespace {

D2D1_COLOR_F to_d2d(uint32_t rgba) noexcept {
  return D2D1::ColorF(static_cast<float>(rgba & 0xFFu) / 255.0f,
                      static_cast<float>((rgba >> 8u) & 0xFFu) / 255.0f,
                      static_cast<float>((rgba >> 16u) & 0xFFu) / 255.0f,
                      static_cast<float>((rgba >> 24u) & 0xFFu) / 255.0f);
}

struct D2DChartBackend {
  ID2D1RenderTarget* rt;
  ID2D1SolidColorBrush* brush;
  ID2D1Factory* factory;
  IDWriteFactory* dwrite;
  ID2D1StrokeStyle* solid;
  ID2D1StrokeStyle* dashed;

  void fill_rrect(float x, float y, float w, float h, float r, uint32_t rgba) const noexcept {
    const float rr = std::clamp(r, 0.0f, 0.5f * std::min(w, h));
    brush->SetColor(to_d2d(rgba));
    rt->FillRoundedRectangle(D2D1::RoundedRect(D2D1::RectF(x, y, x + w, y + h), rr, rr), brush);
  }

  void stroke_rrect(float x, float y, float w, float h, float r, uint32_t rgba, float lw) const noexcept {
    const float rr = std::clamp(r, 0.0f, 0.5f * std::min(w, h));
    brush->SetColor(to_d2d(rgba));
    rt->DrawRoundedRectangle(D2D1::RoundedRect(D2D1::RectF(x, y, x + w, y + h), rr, rr), brush, lw, solid);
  }

  void draw_line(float x0, float y0, float x1, float y1, uint32_t rgba, float lw, bool is_dashed) const noexcept {
    brush->SetColor(to_d2d(rgba));
    rt->DrawLine(D2D1::Point2F(x0, y0), D2D1::Point2F(x1, y1), brush, lw, is_dashed ? dashed : solid);
  }

  void fill_circle(float cx, float cy, float r, uint32_t rgba) const noexcept {
    brush->SetColor(to_d2d(rgba));
    rt->FillEllipse(D2D1::Ellipse(D2D1::Point2F(cx, cy), r, r), brush);
  }

  void draw_polyline(std::span<const charts::Point2f> pts, uint32_t rgba, float lw, bool is_dashed) const noexcept {
    if (pts.size() < 2u) return;
    brush->SetColor(to_d2d(rgba));
    ID2D1StrokeStyle* st = is_dashed ? dashed : solid;
    ID2D1PathGeometry* geo = nullptr;
    ID2D1GeometrySink* sink = nullptr;
    if (factory != nullptr && SUCCEEDED(factory->CreatePathGeometry(&geo)) && SUCCEEDED(geo->Open(&sink))) {
      sink->BeginFigure(D2D1::Point2F(pts[0].x, pts[0].y), D2D1_FIGURE_BEGIN_HOLLOW);
      for (size_t i = 1u; i < pts.size(); ++i) sink->AddLine(D2D1::Point2F(pts[i].x, pts[i].y));
      sink->EndFigure(D2D1_FIGURE_END_OPEN);
      if (SUCCEEDED(sink->Close())) rt->DrawGeometry(geo, brush, lw, st);
    } else {
      for (size_t i = 1u; i < pts.size(); ++i) {
        rt->DrawLine(D2D1::Point2F(pts[i - 1u].x, pts[i - 1u].y), D2D1::Point2F(pts[i].x, pts[i].y), brush, lw, st);
      }
    }
    if (sink != nullptr) sink->Release();
    if (geo != nullptr) geo->Release();
  }

  void fill_polygon(std::span<const charts::Point2f> pts, uint32_t rgba) const noexcept {
    if (pts.size() < 3u || factory == nullptr) return;
    brush->SetColor(to_d2d(rgba));
    ID2D1PathGeometry* geo = nullptr;
    ID2D1GeometrySink* sink = nullptr;
    if (SUCCEEDED(factory->CreatePathGeometry(&geo)) && SUCCEEDED(geo->Open(&sink))) {
      sink->BeginFigure(D2D1::Point2F(pts[0].x, pts[0].y), D2D1_FIGURE_BEGIN_FILLED);
      for (size_t i = 1u; i < pts.size(); ++i) sink->AddLine(D2D1::Point2F(pts[i].x, pts[i].y));
      sink->EndFigure(D2D1_FIGURE_END_CLOSED);
      if (SUCCEEDED(sink->Close())) rt->FillGeometry(geo, brush);
    }
    if (sink != nullptr) sink->Release();
    if (geo != nullptr) geo->Release();
  }

  void draw_text(std::string_view text, float x, float y, float font_size, uint32_t rgba) const noexcept {
    if (dwrite == nullptr || text.empty()) return;
    const std::wstring w = host::utf8_to_wstring_lossy(text);
    if (w.empty()) return;
    IDWriteTextFormat* fmt = nullptr;
    if (FAILED(dwrite->CreateTextFormat(L"Segoe UI", nullptr, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL,
                                        DWRITE_FONT_STRETCH_NORMAL, font_size, L"", &fmt)) ||
        fmt == nullptr) {
      return;
    }
    (void)fmt->SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
    brush->SetColor(to_d2d(rgba));
    rt->DrawText(w.c_str(), static_cast<UINT32>(w.size()), fmt, D2D1::RectF(x, y, x + 240.0f, y + font_size * 1.6f),
                 brush);
    fmt->Release();
  }
};

bool paint_chart_d2d_impl(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, ID2D1Factory* factory,
                          IDWriteFactory* dwrite, const D2D1_RECT_F& bounds, std::span<const uint8_t> spec_bytes,
                          const charts::ChartPalette& palette) noexcept {
  if (rt == nullptr || brush == nullptr || !std::isfinite(bounds.left) || !std::isfinite(bounds.top)) return false;
  const float w = bounds.right - bounds.left;
  const float h = bounds.bottom - bounds.top;
  if (!(w > 0.0f && h > 0.0f)) return false;
  try {
    const std::optional<charts::ChartSpecModelView> spec = charts::decode_spec_view(spec_bytes);
    if (!spec) return false;
    ID2D1StrokeStyle* solid = nullptr;
    ID2D1StrokeStyle* dashed = nullptr;
    if (factory != nullptr) {
      const D2D1_STROKE_STYLE_PROPERTIES sp = D2D1::StrokeStyleProperties(
          D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_LINE_JOIN_ROUND);
      const D2D1_STROKE_STYLE_PROPERTIES dp = D2D1::StrokeStyleProperties(
          D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_LINE_JOIN_ROUND, 10.0f,
          D2D1_DASH_STYLE_DASH);
      (void)factory->CreateStrokeStyle(&sp, nullptr, 0u, &solid);
      (void)factory->CreateStrokeStyle(&dp, nullptr, 0u, &dashed);
    }
    D2D1::Matrix3x2F prev = D2D1::Matrix3x2F::Identity();
    rt->GetTransform(&prev);
    rt->PushAxisAlignedClip(bounds, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    rt->SetTransform(D2D1::Matrix3x2F::Translation(bounds.left, bounds.top) * prev);
    D2DChartBackend backend{rt, brush, factory, dwrite, solid, dashed};
    const bool drawn = charts::draw_chart(*spec, palette, w, h, backend);
    rt->SetTransform(prev);
    rt->PopAxisAlignedClip();
    if (dashed != nullptr) dashed->Release();
    if (solid != nullptr) solid->Release();
    return drawn;
  } catch (...) {
    return false;
  }
}

}  // namespace

bool render_chart_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, ID2D1Factory* factory,
                         const D2D1_RECT_F& bounds, std::span<const uint8_t> spec_bytes,
                         const charts::ChartPalette& palette) noexcept {
  IDWriteFactory* dwrite = nullptr;
  (void)::DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, __uuidof(IDWriteFactory),
                              reinterpret_cast<IUnknown**>(&dwrite));
  const bool ok = paint_chart_d2d_impl(rt, brush, factory, dwrite, bounds, spec_bytes, palette);
  if (dwrite != nullptr) dwrite->Release();
  return ok;
}
#endif

namespace {

class WinChartsPaintComponent final : public nve::win::WinPaintComponent {
 public:
  ~WinChartsPaintComponent() override {
#if defined(_WIN32)
    if (dwrite_ != nullptr) dwrite_->Release();
#endif
  }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NVE_TABLE_CHART_DESC.key; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables&, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full) override {
    state_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                         invalidator, full);
  }

  bool paint(nve::win::WinPaintContext& ctx, uint32_t node_id, const NveLayoutRect& content_rect) override {
#if defined(_WIN32)
    const charts::ChartPaintState::Entry* e = state_.find(node_id);
    if (e == nullptr || e->spec_bytes.empty()) return false;
    if (dwrite_ == nullptr) {
      (void)::DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, __uuidof(IDWriteFactory),
                                  reinterpret_cast<IUnknown**>(&dwrite_));
    }
    const D2D1_RECT_F bounds = D2D1::RectF(content_rect.x, content_rect.y, content_rect.x + content_rect.width,
                                           content_rect.y + content_rect.height);
    return paint_chart_d2d_impl(ctx.rt, ctx.brush, ctx.factory, dwrite_, bounds, e->spec_bytes, e->palette);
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
    if (dwrite_ != nullptr) {
      dwrite_->Release();
      dwrite_ = nullptr;
    }
#endif
  }

 private:
  charts::ChartPaintState state_;
#if defined(_WIN32)
  IDWriteFactory* dwrite_ = nullptr;
#endif
};

}  // namespace

std::unique_ptr<nve::win::WinPaintComponent> make_charts_paint_component() {
  return std::make_unique<WinChartsPaintComponent>();
}

}  // namespace nve::charts_windows
