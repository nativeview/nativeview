// `nve.gauge` Windows `PaintComponent` plugin: portable snapshot preparation + Direct2D circular
// ring / linear bar and DirectWrite value-text painting under `#if defined(_WIN32)`.
#include <nve/gauge/windows/gauge_paint_component.hpp>

#include <algorithm>
#include <cmath>
#include <numbers>
#include <vector>

#if defined(_WIN32)
#include <dwrite.h>
#include <nve/host/utf16.hpp>
#endif

namespace nve::gauge_windows {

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

struct D2DClipTransformGuard {
  ID2D1RenderTarget* rt = nullptr;
  D2D1::Matrix3x2F prev = D2D1::Matrix3x2F::Identity();
  D2DClipTransformGuard(ID2D1RenderTarget* target, const D2D1_RECT_F& bounds) noexcept : rt(target) {
    rt->GetTransform(&prev);
    rt->PushAxisAlignedClip(bounds, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    rt->SetTransform(D2D1::Matrix3x2F::Translation(bounds.left, bounds.top) * prev);
  }
  ~D2DClipTransformGuard() noexcept {
    rt->SetTransform(prev);
    rt->PopAxisAlignedClip();
  }
};

class DWriteGaugeFormatCache {
 public:
  ~DWriteGaugeFormatCache() noexcept { clear(); }
  [[nodiscard]] IDWriteTextFormat* get(IDWriteFactory* dwrite, float font_size) noexcept {
    if (dwrite == nullptr) return nullptr;
    const int sq = std::max(4, static_cast<int>(std::lround(static_cast<double>(font_size) * 4.0)));
    for (const auto& e : entries_) {
      if (e.size_q == sq) return e.fmt;
    }
    IDWriteTextFormat* fmt = nullptr;
    if (FAILED(dwrite->CreateTextFormat(L"Segoe UI", nullptr, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_FONT_STYLE_NORMAL,
                                        DWRITE_FONT_STRETCH_NORMAL, static_cast<float>(sq) / 4.0f, L"", &fmt)) ||
        fmt == nullptr) {
      return nullptr;
    }
    (void)fmt->SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
    (void)fmt->SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
    try {
      if (entries_.size() >= 16u) clear();
      entries_.push_back({sq, fmt});
    } catch (...) {
      fmt->Release();
      return nullptr;
    }
    return fmt;
  }
  void clear() noexcept {
    for (const auto& e : entries_) e.fmt->Release();
    entries_.clear();
  }

 private:
  struct Entry { int size_q = 0; IDWriteTextFormat* fmt = nullptr; };
  std::vector<Entry> entries_;
};

D2D1_COLOR_F to_d2d(host::Rgba c) noexcept {
  return D2D1::ColorF(c.r() / 255.0f, c.g() / 255.0f, c.b() / 255.0f, c.a() / 255.0f);
}

void draw_centered_text_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, IDWriteFactory* dwrite,
                            DWriteGaugeFormatCache& formats, const D2D1_RECT_F& rect, std::string_view text,
                            float font_size, host::Rgba color) noexcept {
  if (dwrite == nullptr || text.empty()) return;
  const std::wstring w = host::utf8_to_wstring_lossy(text);
  if (w.empty()) return;
  IDWriteTextFormat* fmt = formats.get(dwrite, font_size);
  if (fmt == nullptr) return;
  brush->SetColor(to_d2d(color));
  rt->DrawText(w.c_str(), static_cast<UINT32>(w.size()), fmt, rect, brush);
}

bool paint_gauge_d2d_impl(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, ID2D1Factory* factory,
                          IDWriteFactory* dwrite, ID2D1StrokeStyle* round, DWriteGaugeFormatCache& formats,
                          const D2D1_RECT_F& bounds, const gauge::GaugeEntry& entry) noexcept {
  if (rt == nullptr || brush == nullptr || !std::isfinite(bounds.left) || !std::isfinite(bounds.top)) return false;
  const float w = bounds.right - bounds.left;
  const float h = bounds.bottom - bounds.top;
  const std::optional<gauge::GaugeVisual> vis = gauge::compute_visual(entry, w, h);
  if (!vis) return false;

  D2DClipTransformGuard clip_guard(rt, bounds);

  if (vis->circular) {
    const D2D1_ELLIPSE ring = D2D1::Ellipse(D2D1::Point2F(vis->cx, vis->cy), vis->radius, vis->radius);
    brush->SetColor(to_d2d(vis->track));
    rt->DrawEllipse(ring, brush, vis->stroke_w, round);

    if (vis->fraction >= 0.9999f) {
      brush->SetColor(to_d2d(vis->fg));
      rt->DrawEllipse(ring, brush, vis->stroke_w, round);
    } else if (vis->fraction > 0.0f && factory != nullptr) {
      ComGuard<ID2D1PathGeometry> geo;
      ComGuard<ID2D1GeometrySink> sink;
      if (SUCCEEDED(factory->CreatePathGeometry(geo.put())) && SUCCEEDED(geo.p->Open(sink.put()))) {
        const float start_rad = -0.5f * std::numbers::pi_v<float>;
        const float end_rad = start_rad + vis->fraction * 2.0f * std::numbers::pi_v<float>;
        const D2D1_POINT_2F p0 = D2D1::Point2F(vis->cx + vis->radius * std::cos(start_rad),
                                               vis->cy + vis->radius * std::sin(start_rad));
        const D2D1_POINT_2F p1 = D2D1::Point2F(vis->cx + vis->radius * std::cos(end_rad),
                                               vis->cy + vis->radius * std::sin(end_rad));
        sink.p->BeginFigure(p0, D2D1_FIGURE_BEGIN_HOLLOW);
        sink.p->AddArc(D2D1::ArcSegment(p1, D2D1::SizeF(vis->radius, vis->radius), 0.0f,
                                        D2D1_SWEEP_DIRECTION_CLOCKWISE,
                                        vis->fraction >= 0.5f ? D2D1_ARC_SIZE_LARGE : D2D1_ARC_SIZE_SMALL));
        sink.p->EndFigure(D2D1_FIGURE_END_OPEN);
        if (SUCCEEDED(sink.p->Close())) {
          brush->SetColor(to_d2d(vis->fg));
          rt->DrawGeometry(geo.p, brush, vis->stroke_w, round);
        }
      }
    }
    if (!entry.value_text.empty()) {
      draw_centered_text_d2d(rt, brush, dwrite, formats, D2D1::RectF(0.0f, 0.0f, w, h), entry.value_text,
                             vis->font_size, vis->text_color);
    }
  } else {
    const D2D1_RECT_F track_r = D2D1::RectF(0.0f, vis->bar_y, w, vis->bar_y + vis->bar_h);
    const D2D1_ROUNDED_RECT track_rr = D2D1::RoundedRect(track_r, vis->bar_r, vis->bar_r);
    brush->SetColor(to_d2d(vis->track));
    rt->FillRoundedRectangle(track_rr, brush);
    if (vis->fill_w > 0.0f) {
      const float fill_r = std::min(vis->bar_r, vis->fill_w * 0.5f);
      const D2D1_ROUNDED_RECT fill_rr =
          D2D1::RoundedRect(D2D1::RectF(0.0f, vis->bar_y, vis->fill_w, vis->bar_y + vis->bar_h), fill_r, fill_r);
      ComGuard<ID2D1RoundedRectangleGeometry> mask;
      ComGuard<ID2D1Layer> layer;
      if (factory != nullptr && SUCCEEDED(factory->CreateRoundedRectangleGeometry(track_rr, mask.put())) &&
          SUCCEEDED(rt->CreateLayer(nullptr, layer.put()))) {
        rt->PushLayer(D2D1::LayerParameters(track_r, mask.p, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                                            D2D1::IdentityMatrix(), 1.0f, nullptr, D2D1_LAYER_OPTIONS_NONE),
                      layer.p);
        brush->SetColor(to_d2d(vis->fg));
        rt->FillRoundedRectangle(fill_rr, brush);
        rt->PopLayer();
      } else {
        rt->PushAxisAlignedClip(track_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        brush->SetColor(to_d2d(vis->fg));
        rt->FillRoundedRectangle(fill_rr, brush);
        rt->PopAxisAlignedClip();
      }
    }
  }
  return true;
}

}  // namespace

bool render_gauge_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, ID2D1Factory* factory,
                         const D2D1_RECT_F& bounds, const gauge::GaugeEntry& entry) noexcept {
  ComGuard<IDWriteFactory> dwrite;
  if (!entry.value_text.empty()) {
    (void)::DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, __uuidof(IDWriteFactory),
                                reinterpret_cast<IUnknown**>(dwrite.put()));
  }
  ComGuard<ID2D1StrokeStyle> round;
  if (factory != nullptr) {
    const D2D1_STROKE_STYLE_PROPERTIES props = D2D1::StrokeStyleProperties(
        D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_LINE_JOIN_ROUND);
    (void)factory->CreateStrokeStyle(&props, nullptr, 0u, round.put());
  }
  DWriteGaugeFormatCache local_formats;
  return paint_gauge_d2d_impl(rt, brush, factory, dwrite.p, round.p, local_formats, bounds, entry);
}
#endif

namespace {

class WinGaugePaintComponent final : public nve::win::WinPaintComponent {
 public:
  ~WinGaugePaintComponent() override { prune_resources(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NVE_TABLE_GAUGE_DESC.key; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }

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
    if (ctx.factory != cached_factory_) {
      if (round_stroke_ != nullptr) {
        round_stroke_->Release();
        round_stroke_ = nullptr;
      }
      cached_factory_ = ctx.factory;
      if (cached_factory_ != nullptr) {
        const D2D1_STROKE_STYLE_PROPERTIES props = D2D1::StrokeStyleProperties(
            D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_LINE_JOIN_ROUND);
        (void)cached_factory_->CreateStrokeStyle(&props, nullptr, 0u, &round_stroke_);
      }
    }
    const D2D1_RECT_F bounds = D2D1::RectF(content_rect.x, content_rect.y, content_rect.x + content_rect.width,
                                           content_rect.y + content_rect.height);
    return paint_gauge_d2d_impl(ctx.rt, ctx.brush, ctx.factory, dwrite_, round_stroke_, formats_, bounds, *e);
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
    formats_.clear();
    if (round_stroke_ != nullptr) {
      round_stroke_->Release();
      round_stroke_ = nullptr;
    }
    cached_factory_ = nullptr;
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
  DWriteGaugeFormatCache formats_;
  ID2D1Factory* cached_factory_ = nullptr;
  ID2D1StrokeStyle* round_stroke_ = nullptr;
#endif
};

}  // namespace

std::unique_ptr<nve::win::WinPaintComponent> make_gauge_paint_component() {
  return std::make_unique<WinGaugePaintComponent>();
}

}  // namespace nve::gauge_windows
