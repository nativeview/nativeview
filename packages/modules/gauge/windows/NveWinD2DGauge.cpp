// `nve.gauge` Windows `PaintComponent` plugin: portable snapshot preparation + Direct2D circular
// ring / linear bar and DirectWrite value-text painting under `#if defined(_WIN32)`.
#include <nve/gauge/windows/gauge_paint_component.hpp>

#include <cmath>
#include <numbers>

#if defined(_WIN32)
#include <dwrite.h>
#include <nve/host/utf16.hpp>
#endif

namespace nve::gauge_windows {

#if defined(_WIN32)
namespace {

D2D1_COLOR_F to_d2d(host::Rgba c) noexcept {
  return D2D1::ColorF(c.r() / 255.0f, c.g() / 255.0f, c.b() / 255.0f, c.a() / 255.0f);
}

void draw_centered_text_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, IDWriteFactory* dwrite,
                            const D2D1_RECT_F& rect, std::string_view text, float font_size,
                            host::Rgba color) noexcept {
  if (dwrite == nullptr || text.empty()) return;
  const std::wstring w = host::utf8_to_wstring_lossy(text);
  if (w.empty()) return;
  IDWriteTextFormat* fmt = nullptr;
  if (FAILED(dwrite->CreateTextFormat(L"Segoe UI", nullptr, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_FONT_STYLE_NORMAL,
                                      DWRITE_FONT_STRETCH_NORMAL, font_size, L"", &fmt)) ||
      fmt == nullptr) {
    return;
  }
  (void)fmt->SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
  (void)fmt->SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
  brush->SetColor(to_d2d(color));
  rt->DrawText(w.c_str(), static_cast<UINT32>(w.size()), fmt, rect, brush);
  fmt->Release();
}

bool paint_gauge_d2d_impl(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, ID2D1Factory* factory,
                          IDWriteFactory* dwrite, const D2D1_RECT_F& bounds,
                          const gauge::GaugeEntry& entry) noexcept {
  if (rt == nullptr || brush == nullptr || !std::isfinite(bounds.left) || !std::isfinite(bounds.top)) return false;
  const float w = bounds.right - bounds.left;
  const float h = bounds.bottom - bounds.top;
  const std::optional<gauge::GaugeVisual> vis = gauge::compute_visual(entry, w, h);
  if (!vis) return false;

  D2D1::Matrix3x2F prev = D2D1::Matrix3x2F::Identity();
  rt->GetTransform(&prev);
  rt->PushAxisAlignedClip(bounds, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
  rt->SetTransform(D2D1::Matrix3x2F::Translation(bounds.left, bounds.top) * prev);

  if (vis->circular) {
    ID2D1StrokeStyle* round = nullptr;
    if (factory != nullptr) {
      const D2D1_STROKE_STYLE_PROPERTIES props = D2D1::StrokeStyleProperties(
          D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_LINE_JOIN_ROUND);
      (void)factory->CreateStrokeStyle(&props, nullptr, 0u, &round);
    }
    const D2D1_ELLIPSE ring = D2D1::Ellipse(D2D1::Point2F(vis->cx, vis->cy), vis->radius, vis->radius);
    brush->SetColor(to_d2d(vis->track));
    rt->DrawEllipse(ring, brush, vis->stroke_w, round);

    if (vis->fraction >= 0.9999f) {
      brush->SetColor(to_d2d(vis->fg));
      rt->DrawEllipse(ring, brush, vis->stroke_w, round);
    } else if (vis->fraction > 0.0f && factory != nullptr) {
      ID2D1PathGeometry* geo = nullptr;
      ID2D1GeometrySink* sink = nullptr;
      if (SUCCEEDED(factory->CreatePathGeometry(&geo)) && SUCCEEDED(geo->Open(&sink))) {
        const float start_rad = -0.5f * std::numbers::pi_v<float>;
        const float end_rad = start_rad + vis->fraction * 2.0f * std::numbers::pi_v<float>;
        const D2D1_POINT_2F p0 = D2D1::Point2F(vis->cx + vis->radius * std::cos(start_rad),
                                               vis->cy + vis->radius * std::sin(start_rad));
        const D2D1_POINT_2F p1 = D2D1::Point2F(vis->cx + vis->radius * std::cos(end_rad),
                                               vis->cy + vis->radius * std::sin(end_rad));
        sink->BeginFigure(p0, D2D1_FIGURE_BEGIN_HOLLOW);
        sink->AddArc(D2D1::ArcSegment(p1, D2D1::SizeF(vis->radius, vis->radius), 0.0f,
                                      D2D1_SWEEP_DIRECTION_CLOCKWISE,
                                      vis->fraction >= 0.5f ? D2D1_ARC_SIZE_LARGE : D2D1_ARC_SIZE_SMALL));
        sink->EndFigure(D2D1_FIGURE_END_OPEN);
        if (SUCCEEDED(sink->Close())) {
          brush->SetColor(to_d2d(vis->fg));
          rt->DrawGeometry(geo, brush, vis->stroke_w, round);
        }
      }
      if (sink != nullptr) sink->Release();
      if (geo != nullptr) geo->Release();
    }
    if (round != nullptr) round->Release();
    if (!entry.value_text.empty()) {
      draw_centered_text_d2d(rt, brush, dwrite, D2D1::RectF(0.0f, 0.0f, w, h), entry.value_text, vis->font_size,
                             vis->text_color);
    }
  } else {
    const D2D1_RECT_F track_r = D2D1::RectF(0.0f, vis->bar_y, w, vis->bar_y + vis->bar_h);
    brush->SetColor(to_d2d(vis->track));
    rt->FillRoundedRectangle(D2D1::RoundedRect(track_r, vis->bar_r, vis->bar_r), brush);
    if (vis->fill_w > 0.0f) {
      rt->PushAxisAlignedClip(track_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
      brush->SetColor(to_d2d(vis->fg));
      rt->FillRoundedRectangle(
          D2D1::RoundedRect(D2D1::RectF(0.0f, vis->bar_y, vis->fill_w, vis->bar_y + vis->bar_h), vis->bar_r,
                            vis->bar_r),
          brush);
      rt->PopAxisAlignedClip();
    }
  }

  rt->SetTransform(prev);
  rt->PopAxisAlignedClip();
  return true;
}

}  // namespace

bool render_gauge_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, ID2D1Factory* factory,
                         const D2D1_RECT_F& bounds, const gauge::GaugeEntry& entry) noexcept {
  IDWriteFactory* dwrite = nullptr;
  if (!entry.value_text.empty()) {
    (void)::DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, __uuidof(IDWriteFactory),
                                reinterpret_cast<IUnknown**>(&dwrite));
  }
  const bool ok = paint_gauge_d2d_impl(rt, brush, factory, dwrite, bounds, entry);
  if (dwrite != nullptr) dwrite->Release();
  return ok;
}
#endif

namespace {

class WinGaugePaintComponent final : public nve::win::WinPaintComponent {
 public:
  ~WinGaugePaintComponent() override {
#if defined(_WIN32)
    if (dwrite_ != nullptr) dwrite_->Release();
#endif
  }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NVE_TABLE_GAUGE_DESC.key; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t>, host::ResourceBinder&, host::ResourceLookup,
                     host::PaintInvalidator invalidator, bool full) override {
    state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners, invalidator, full);
  }

  bool paint(nve::win::WinPaintContext& ctx, uint32_t node_id, const NveLayoutRect& content_rect) override {
#if defined(_WIN32)
    const gauge::GaugeEntry* e = state_.find(node_id);
    if (e == nullptr) return false;
    if (!e->value_text.empty() && dwrite_ == nullptr) {
      (void)::DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, __uuidof(IDWriteFactory),
                                  reinterpret_cast<IUnknown**>(&dwrite_));
    }
    const D2D1_RECT_F bounds = D2D1::RectF(content_rect.x, content_rect.y, content_rect.x + content_rect.width,
                                           content_rect.y + content_rect.height);
    return paint_gauge_d2d_impl(ctx.rt, ctx.brush, ctx.factory, dwrite_, bounds, *e);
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
  gauge::GaugePaintState state_;
#if defined(_WIN32)
  IDWriteFactory* dwrite_ = nullptr;
#endif
};

}  // namespace

std::unique_ptr<nve::win::WinPaintComponent> make_gauge_paint_component() {
  return std::make_unique<WinGaugePaintComponent>();
}

}  // namespace nve::gauge_windows
