// `nv.chart` Windows `PaintComponent` plugin: portable snapshot preparation + Direct2D/DirectWrite
// chart painting through `nv::charts::draw_chart` under `#if defined(_WIN32)`.
#include <nv/charts/layout.hpp>
#include <nv/charts/windows/chart.hpp>
#include <nv/charts/windows/paint_component.hpp>

#include <algorithm>
#include <cmath>
#include <vector>

#if defined(_WIN32)
#include <nv/windows/d2d_clip_guard.hpp>
#include <dwrite.h>
#include <nv/host/utf16.hpp>
#endif

namespace nv::charts_windows {

#if defined(_WIN32)
namespace {

template <class T>
struct ComGuard {
  T* p = nullptr;
  ComGuard() = default;
  explicit ComGuard(T* ptr) noexcept : p(ptr) {}
  ~ComGuard() noexcept { reset(); }
  ComGuard(const ComGuard&) = delete;
  ComGuard& operator=(const ComGuard&) = delete;
  void reset() noexcept {
    if (p != nullptr) {
      p->Release();
      p = nullptr;
    }
  }
  [[nodiscard]] T** put() noexcept {
    reset();
    return &p;
  }
};

using nv::win::D2DClipTransformGuard;

class DWriteFormatCache {
 public:
  ~DWriteFormatCache() noexcept { clear(); }
  DWriteFormatCache() = default;
  DWriteFormatCache(const DWriteFormatCache&) = delete;
  DWriteFormatCache& operator=(const DWriteFormatCache&) = delete;

  [[nodiscard]] IDWriteTextFormat* get(IDWriteFactory* dwrite, float font_size) noexcept {
    if (dwrite == nullptr) return nullptr;
    const int sq = std::max(4, static_cast<int>(std::lround(static_cast<double>(font_size) * 4.0)));
    for (const auto& e : entries_) {
      if (e.size_q == sq) return e.fmt;
    }
    IDWriteTextFormat* fmt = nullptr;
    if (FAILED(dwrite->CreateTextFormat(L"Segoe UI", nullptr, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL,
                                        DWRITE_FONT_STRETCH_NORMAL, static_cast<float>(sq) / 4.0f, L"", &fmt)) ||
        fmt == nullptr) {
      return nullptr;
    }
    (void)fmt->SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
    try {
      if (entries_.size() >= 32u) clear();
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
  DWriteFormatCache* format_cache;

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
    ComGuard<ID2D1PathGeometry> geo;
    ComGuard<ID2D1GeometrySink> sink;
    if (factory != nullptr && SUCCEEDED(factory->CreatePathGeometry(geo.put())) && SUCCEEDED(geo.p->Open(sink.put()))) {
      sink.p->BeginFigure(D2D1::Point2F(pts[0].x, pts[0].y), D2D1_FIGURE_BEGIN_HOLLOW);
      for (size_t i = 1u; i < pts.size(); ++i) sink.p->AddLine(D2D1::Point2F(pts[i].x, pts[i].y));
      sink.p->EndFigure(D2D1_FIGURE_END_OPEN);
      if (SUCCEEDED(sink.p->Close())) rt->DrawGeometry(geo.p, brush, lw, st);
    } else {
      for (size_t i = 1u; i < pts.size(); ++i) {
        rt->DrawLine(D2D1::Point2F(pts[i - 1u].x, pts[i - 1u].y), D2D1::Point2F(pts[i].x, pts[i].y), brush, lw, st);
      }
    }
  }

  void fill_polygon(std::span<const charts::Point2f> pts, uint32_t rgba) const noexcept {
    if (pts.size() < 3u || factory == nullptr) return;
    brush->SetColor(to_d2d(rgba));
    ComGuard<ID2D1PathGeometry> geo;
    ComGuard<ID2D1GeometrySink> sink;
    if (SUCCEEDED(factory->CreatePathGeometry(geo.put())) && SUCCEEDED(geo.p->Open(sink.put()))) {
      sink.p->BeginFigure(D2D1::Point2F(pts[0].x, pts[0].y), D2D1_FIGURE_BEGIN_FILLED);
      for (size_t i = 1u; i < pts.size(); ++i) sink.p->AddLine(D2D1::Point2F(pts[i].x, pts[i].y));
      sink.p->EndFigure(D2D1_FIGURE_END_CLOSED);
      if (SUCCEEDED(sink.p->Close())) rt->FillGeometry(geo.p, brush);
    }
  }

  void draw_text(std::string_view text, float x, float y, float font_size, uint32_t rgba) const noexcept {
    if (dwrite == nullptr || text.empty() || format_cache == nullptr) return;
    const std::wstring w = host::utf8_to_wstring_lossy(text);
    if (w.empty()) return;
    IDWriteTextFormat* fmt = format_cache->get(dwrite, font_size);
    if (fmt == nullptr) return;
    brush->SetColor(to_d2d(rgba));
    rt->DrawText(w.c_str(), static_cast<UINT32>(w.size()), fmt, D2D1::RectF(x, y, x + 240.0f, y + font_size * 1.6f),
                 brush);
  }
};

void create_stroke_styles(ID2D1Factory* factory, ID2D1StrokeStyle** solid, ID2D1StrokeStyle** dashed) noexcept {
  if (factory == nullptr) return;
  const D2D1_STROKE_STYLE_PROPERTIES sp = D2D1::StrokeStyleProperties(
      D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_LINE_JOIN_ROUND);
  const D2D1_STROKE_STYLE_PROPERTIES dp = D2D1::StrokeStyleProperties(
      D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_LINE_JOIN_ROUND, 10.0f,
      D2D1_DASH_STYLE_DASH);
  (void)factory->CreateStrokeStyle(&sp, nullptr, 0u, solid);
  (void)factory->CreateStrokeStyle(&dp, nullptr, 0u, dashed);
}

bool paint_chart_d2d_impl(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, ID2D1Factory* factory,
                          IDWriteFactory* dwrite, ID2D1StrokeStyle* solid, ID2D1StrokeStyle* dashed,
                          DWriteFormatCache& format_cache, const D2D1_RECT_F& bounds,
                          const charts::ChartSpecModelView& spec, const charts::ChartPalette& palette,
                          charts::ChartLayoutCache* cache, uint64_t spec_generation,
                          std::optional<charts::ChartSelection> selected) noexcept {
  if (rt == nullptr || brush == nullptr || !std::isfinite(bounds.left) || !std::isfinite(bounds.top)) return false;
  const float w = bounds.right - bounds.left;
  const float h = bounds.bottom - bounds.top;
  if (!(w > 0.0f && h > 0.0f)) return false;
  try {
    D2DClipTransformGuard clip_guard(rt, bounds);
    D2DChartBackend backend{rt, brush, factory, dwrite, solid, dashed, &format_cache};
    return charts::draw_chart(spec, palette, w, h, backend, cache, spec_generation, selected);
  } catch (...) {
    return false;
  }
}

}  // namespace

bool render_chart_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, ID2D1Factory* factory,
                         const D2D1_RECT_F& bounds, const charts::ChartSpecModelView& spec,
                         const charts::ChartPalette& palette, charts::ChartLayoutCache* cache,
                         uint64_t spec_generation, std::optional<charts::ChartSelection> selected) noexcept {
  ComGuard<IDWriteFactory> dwrite;
  (void)::DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, __uuidof(IDWriteFactory),
                              reinterpret_cast<IUnknown**>(dwrite.put()));
  ComGuard<ID2D1StrokeStyle> solid;
  ComGuard<ID2D1StrokeStyle> dashed;
  create_stroke_styles(factory, solid.put(), dashed.put());
  DWriteFormatCache local_formats;
  return paint_chart_d2d_impl(rt, brush, factory, dwrite.p, solid.p, dashed.p, local_formats, bounds, spec, palette,
                              cache, spec_generation, selected);
}

bool render_chart_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, ID2D1Factory* factory,
                         const D2D1_RECT_F& bounds, std::span<const uint8_t> spec_bytes,
                         const charts::ChartPalette& palette,
                         std::optional<charts::ChartSelection> selected) noexcept {
  try {
    const std::optional<charts::ChartSpecModelView> spec = charts::decode_spec_view(spec_bytes);
    if (!spec) return false;
    return render_chart_to_d2d(rt, brush, factory, bounds, *spec, palette, nullptr, 0u, selected);
  } catch (...) {
    return false;
  }
}
#endif

namespace {

class WinChartsPaintComponent final : public nv::win::WinPaintComponent {
 public:
  ~WinChartsPaintComponent() override { prune_resources(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_CHART_DESC.key; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables&, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full) override {
    state_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                         invalidator, full);
  }

  bool paint(nv::win::WinPaintContext& ctx, uint32_t node_id, const NvLayoutRect& content_rect) override {
#if defined(_WIN32)
    const charts::ChartPaintState::Entry* e = state_.find(node_id);
    if (e == nullptr || !e->decoded_spec) return false;
    if (dwrite_ == nullptr) {
      (void)::DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, __uuidof(IDWriteFactory),
                                  reinterpret_cast<IUnknown**>(&dwrite_));
    }
    if (ctx.factory != cached_factory_) {
      release_strokes();
      cached_factory_ = ctx.factory;
      create_stroke_styles(cached_factory_, &solid_stroke_, &dashed_stroke_);
    }
    const D2D1_RECT_F bounds = D2D1::RectF(content_rect.x, content_rect.y, content_rect.x + content_rect.width,
                                           content_rect.y + content_rect.height);
    return paint_chart_d2d_impl(ctx.rt, ctx.brush, ctx.factory, dwrite_, solid_stroke_, dashed_stroke_, formats_,
                                bounds, *e->decoded_spec, e->palette, &e->layout_cache, e->spec_generation,
                                e->selected);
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
    release_strokes();
    cached_factory_ = nullptr;
    if (dwrite_ != nullptr) {
      dwrite_->Release();
      dwrite_ = nullptr;
    }
#endif
  }

 private:
#if defined(_WIN32)
  void release_strokes() noexcept {
    if (dashed_stroke_ != nullptr) {
      dashed_stroke_->Release();
      dashed_stroke_ = nullptr;
    }
    if (solid_stroke_ != nullptr) {
      solid_stroke_->Release();
      solid_stroke_ = nullptr;
    }
  }
#endif

  charts::ChartPaintState state_;
#if defined(_WIN32)
  IDWriteFactory* dwrite_ = nullptr;
  DWriteFormatCache formats_;
  ID2D1Factory* cached_factory_ = nullptr;
  ID2D1StrokeStyle* solid_stroke_ = nullptr;
  ID2D1StrokeStyle* dashed_stroke_ = nullptr;
#endif
};

}  // namespace

std::unique_ptr<nv::win::WinPaintComponent> make_charts_paint_component() {
  return std::make_unique<WinChartsPaintComponent>();
}

struct NvChartRenderer::Impl {
  charts::ChartViewState state;
#if defined(_WIN32)
  IDWriteFactory* dwrite = nullptr;
  DWriteFormatCache formats;
  ID2D1Factory* cached_factory = nullptr;
  ID2D1StrokeStyle* solid_stroke = nullptr;
  ID2D1StrokeStyle* dashed_stroke = nullptr;

  void release_strokes() noexcept {
    if (dashed_stroke != nullptr) {
      dashed_stroke->Release();
      dashed_stroke = nullptr;
    }
    if (solid_stroke != nullptr) {
      solid_stroke->Release();
      solid_stroke = nullptr;
    }
  }

  void prune() noexcept {
    formats.clear();
    release_strokes();
    cached_factory = nullptr;
    if (dwrite != nullptr) {
      dwrite->Release();
      dwrite = nullptr;
    }
  }

  ~Impl() { prune(); }
#endif
};

NvChartRenderer::NvChartRenderer() : impl_(std::make_unique<Impl>()) {}
NvChartRenderer::~NvChartRenderer() = default;

bool NvChartRenderer::set_spec_bytes(std::span<const uint8_t> spec_bytes) {
  return impl_->state.set_spec_bytes(spec_bytes);
}

void NvChartRenderer::set_palette(const charts::ChartPalette& palette) noexcept {
  impl_->state.set_palette(palette);
}

bool NvChartRenderer::set_palette_bytes(std::span<const uint8_t> palette_bytes) {
  return impl_->state.set_palette_bytes(palette_bytes);
}

void NvChartRenderer::set_selected(std::optional<charts::ChartSelection> selected) noexcept {
  impl_->state.set_selected(selected);
}

void NvChartRenderer::clear() noexcept { impl_->state.clear(); }

void NvChartRenderer::prune_resources() noexcept {
#if defined(_WIN32)
  impl_->prune();
#endif
}

bool NvChartRenderer::has_spec() const noexcept { return impl_->state.has_spec(); }

const charts::ChartPalette& NvChartRenderer::palette() const noexcept { return impl_->state.palette(); }

std::optional<charts::ChartSelection> NvChartRenderer::selected() const noexcept { return impl_->state.selected(); }

std::optional<charts::ChartSelection> NvChartRenderer::hit_test(float width, float height, float x, float y) const {
  return impl_->state.hit_test(width, height, x, y);
}

#if defined(_WIN32)
bool NvChartRenderer::render(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, ID2D1Factory* factory,
                             const D2D1_RECT_F& bounds) noexcept {
  const charts::ChartSpecModelView* spec = impl_->state.spec();
  if (spec == nullptr) return false;
  if (impl_->dwrite == nullptr) {
    (void)::DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, __uuidof(IDWriteFactory),
                                reinterpret_cast<IUnknown**>(&impl_->dwrite));
  }
  if (factory != impl_->cached_factory) {
    impl_->release_strokes();
    impl_->cached_factory = factory;
    create_stroke_styles(impl_->cached_factory, &impl_->solid_stroke, &impl_->dashed_stroke);
  }
  return paint_chart_d2d_impl(rt, brush, factory, impl_->dwrite, impl_->solid_stroke, impl_->dashed_stroke,
                              impl_->formats, bounds, *spec, impl_->state.palette(), &impl_->state.layout_cache(),
                              impl_->state.spec_generation(), impl_->state.selected());
}
#endif

}  // namespace nv::charts_windows
