// `nv.chart` on GTK4: Bar/StackedBar/Line/Area/Sparkline/Treemap/Heatmap charts rendered via
// Cairo + Pango through the shared `nv::charts::draw_chart` driver as a `GtkPaintComponent`.
#include <nv/charts/layout.hpp>
#include <nv/charts/gtk/chart.hpp>
#include <nv/charts/gtk/paint_component.hpp>
#include <nv/paint_helpers.hpp>

#include <pango/pangocairo.h>

#include <algorithm>
#include <cmath>
#include <limits>
#include <numbers>
#include <utility>
#include <vector>

namespace nv::charts_gtk {

namespace {

constexpr double kPi = std::numbers::pi;

struct CairoSaveGuard {
  cairo_t* cr;
  explicit CairoSaveGuard(cairo_t* c) noexcept : cr(c) { cairo_save(cr); }
  ~CairoSaveGuard() noexcept { cairo_restore(cr); }
  CairoSaveGuard(const CairoSaveGuard&) = delete;
  CairoSaveGuard& operator=(const CairoSaveGuard&) = delete;
};

struct PangoLayoutGuard {
  PangoLayout* p = nullptr;
  explicit PangoLayoutGuard(PangoLayout* l) noexcept : p(l) {}
  ~PangoLayoutGuard() noexcept { if (p != nullptr) g_object_unref(p); }
  PangoLayoutGuard(const PangoLayoutGuard&) = delete;
  PangoLayoutGuard& operator=(const PangoLayoutGuard&) = delete;
};

class PangoFontCache {
 public:
  ~PangoFontCache() { clear(); }
  PangoFontCache() = default;
  PangoFontCache(const PangoFontCache&) = delete;
  PangoFontCache& operator=(const PangoFontCache&) = delete;

  [[nodiscard]] PangoFontDescription* get(float font_size, PangoWeight weight = PANGO_WEIGHT_NORMAL) {
    const int size_q = std::max(4, static_cast<int>(std::lround(static_cast<double>(font_size) * 4.0)));
    for (const auto& e : entries_) {
      if (e.size_q == size_q && e.weight == weight) return e.desc;
    }
    PangoFontDescription* desc = pango_font_description_new();
    pango_font_description_set_family(desc, "sans-serif");
    pango_font_description_set_weight(desc, weight);
    pango_font_description_set_absolute_size(desc, (static_cast<double>(size_q) / 4.0) * PANGO_SCALE);
    if (entries_.size() >= 32u) clear();
    entries_.push_back({size_q, weight, desc});
    return desc;
  }

  void clear() noexcept {
    for (const auto& e : entries_) pango_font_description_free(e.desc);
    entries_.clear();
  }

 private:
  struct Entry {
    int size_q = 0;
    PangoWeight weight = PANGO_WEIGHT_NORMAL;
    PangoFontDescription* desc = nullptr;
  };
  std::vector<Entry> entries_;
};

void set_rgba(cairo_t* cr, uint32_t rgba) noexcept {
  const double r = static_cast<double>(rgba & 0xFFu) / 255.0;
  const double g = static_cast<double>((rgba >> 8u) & 0xFFu) / 255.0;
  const double b = static_cast<double>((rgba >> 16u) & 0xFFu) / 255.0;
  const double a = static_cast<double>((rgba >> 24u) & 0xFFu) / 255.0;
  cairo_set_source_rgba(cr, r, g, b, a);
}

struct CairoChartBackend {
  cairo_t* cr;
  PangoLayout* layout;
  PangoFontCache* font_cache;

  void trace_rrect(float x, float y, float w, float h, float r) const noexcept {
    cairo_new_path(cr);
    cairo_new_sub_path(cr);
    host::trace_rounded_rect(x, y, w, h, r, [c = cr](double cx, double cy, double rr, double a0, double a1) {
      cairo_arc(c, cx, cy, rr, a0, a1);
    });
    cairo_close_path(cr);
  }

  void fill_rrect(float x, float y, float w, float h, float r, uint32_t rgba) noexcept {
    trace_rrect(x, y, w, h, r);
    set_rgba(cr, rgba);
    cairo_fill(cr);
  }

  void stroke_rrect(float x, float y, float w, float h, float r, uint32_t rgba, float lw) noexcept {
    trace_rrect(x, y, w, h, r);
    set_rgba(cr, rgba);
    cairo_set_line_width(cr, lw);
    cairo_set_dash(cr, nullptr, 0, 0.0);
    cairo_stroke(cr);
  }

  void draw_line(float x0, float y0, float x1, float y1, uint32_t rgba, float lw, bool dashed) noexcept {
    cairo_new_path(cr);
    cairo_move_to(cr, x0, y0);
    cairo_line_to(cr, x1, y1);
    set_rgba(cr, rgba);
    cairo_set_line_width(cr, lw);
    cairo_set_line_cap(cr, CAIRO_LINE_CAP_ROUND);
    if (dashed) {
      const double pattern[2] = {5.0, 3.0};
      cairo_set_dash(cr, pattern, 2, 0.0);
    } else {
      cairo_set_dash(cr, nullptr, 0, 0.0);
    }
    cairo_stroke(cr);
  }

  void fill_circle(float cx, float cy, float r, uint32_t rgba) noexcept {
    cairo_new_path(cr);
    cairo_arc(cr, cx, cy, r, 0.0, 2.0 * kPi);
    set_rgba(cr, rgba);
    cairo_fill(cr);
  }

  void draw_polyline(std::span<const charts::Point2f> pts, uint32_t rgba, float lw, bool dashed) noexcept {
    if (pts.size() < 2u) return;
    cairo_new_path(cr);
    cairo_move_to(cr, pts[0].x, pts[0].y);
    for (size_t i = 1u; i < pts.size(); ++i) cairo_line_to(cr, pts[i].x, pts[i].y);
    set_rgba(cr, rgba);
    cairo_set_line_width(cr, lw);
    cairo_set_line_cap(cr, CAIRO_LINE_CAP_ROUND);
    cairo_set_line_join(cr, CAIRO_LINE_JOIN_ROUND);
    if (dashed) {
      const double pattern[2] = {5.0, 3.0};
      cairo_set_dash(cr, pattern, 2, 0.0);
    } else {
      cairo_set_dash(cr, nullptr, 0, 0.0);
    }
    cairo_stroke(cr);
  }

  void fill_polygon(std::span<const charts::Point2f> pts, uint32_t rgba) noexcept {
    if (pts.size() < 3u) return;
    cairo_new_path(cr);
    cairo_move_to(cr, pts[0].x, pts[0].y);
    for (size_t i = 1u; i < pts.size(); ++i) cairo_line_to(cr, pts[i].x, pts[i].y);
    cairo_close_path(cr);
    set_rgba(cr, rgba);
    cairo_fill(cr);
  }

  void draw_text(std::string_view text, float x, float y, float font_size, uint32_t rgba) {
    if (text.empty() || layout == nullptr || font_cache == nullptr) return;
    pango_layout_set_font_description(layout, font_cache->get(font_size));
    pango_layout_set_text(layout, text.data(), static_cast<int>(text.size()));
    set_rgba(cr, rgba);
    cairo_move_to(cr, x, y);
    pango_cairo_show_layout(cr, layout);
  }
};

bool render_chart_impl(cairo_t* cr, double width, double height, const charts::ChartSpecModelView& spec,
                       const charts::ChartPalette& palette, charts::ChartLayoutCache* cache, uint64_t spec_generation,
                       PangoFontCache& font_cache, std::optional<charts::ChartSelection> selected) noexcept {
  constexpr double kMaxFloat = static_cast<double>(std::numeric_limits<float>::max());
  if (cr == nullptr || !std::isfinite(width) || !std::isfinite(height) || width <= 0.0 || height <= 0.0 ||
      width > kMaxFloat || height > kMaxFloat) {
    return false;
  }
  try {
    CairoSaveGuard save(cr);
    cairo_set_antialias(cr, CAIRO_ANTIALIAS_DEFAULT);
    cairo_new_path(cr);
    cairo_rectangle(cr, 0.0, 0.0, width, height);
    cairo_clip(cr);
    PangoLayoutGuard layout(pango_cairo_create_layout(cr));
    CairoChartBackend backend{cr, layout.p, &font_cache};
    return charts::draw_chart(spec, palette, static_cast<float>(width), static_cast<float>(height), backend, cache,
                              spec_generation, selected);
  } catch (...) {
    return false;
  }
}

class GtkChartsPaintComponent final : public nv::gtk::GtkPaintComponent {
 public:
  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_CHART_DESC.key; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables&, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full) override {
    state_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                         invalidator, full);
  }

  bool paint(nv::gtk::GtkPaintContext& ctx, uint32_t node_id, const NvLayoutRect& content_rect) override {
    const charts::ChartPaintState::Entry* e = state_.find(node_id);
    if (e == nullptr || !e->decoded_spec || ctx.cr == nullptr) return false;
    if (!std::isfinite(content_rect.x) || !std::isfinite(content_rect.y)) return false;
    CairoSaveGuard offset_guard(ctx.cr);
    if (content_rect.x != 0.0f || content_rect.y != 0.0f) {
      cairo_translate(ctx.cr, static_cast<double>(content_rect.x), static_cast<double>(content_rect.y));
    }
    return render_chart_impl(ctx.cr, static_cast<double>(content_rect.width), static_cast<double>(content_rect.height),
                             *e->decoded_spec, e->palette, &e->layout_cache, e->spec_generation, font_cache_,
                             e->selected);
  }

  void clear() noexcept override { state_.clear(); }
  void prune_resources() noexcept override { font_cache_.clear(); }

 private:
  charts::ChartPaintState state_;
  PangoFontCache font_cache_;
};

}  // namespace

bool render_chart_to_cairo(cairo_t* cr, double width, double height, const charts::ChartSpecModelView& spec,
                           const charts::ChartPalette& palette, charts::ChartLayoutCache* cache,
                           uint64_t spec_generation, std::optional<charts::ChartSelection> selected) noexcept {
  PangoFontCache local_fonts;
  return render_chart_impl(cr, width, height, spec, palette, cache, spec_generation, local_fonts, selected);
}

bool render_chart_to_cairo(cairo_t* cr, double width, double height, std::span<const uint8_t> spec_bytes,
                           const charts::ChartPalette& palette,
                           std::optional<charts::ChartSelection> selected) noexcept {
  try {
    const std::optional<charts::ChartSpecModelView> spec = charts::decode_spec_view(spec_bytes);
    if (!spec) return false;
    return render_chart_to_cairo(cr, width, height, *spec, palette, nullptr, 0u, selected);
  } catch (...) {
    return false;
  }
}

std::unique_ptr<nv::gtk::GtkPaintComponent> make_charts_paint_component() {
  return std::make_unique<GtkChartsPaintComponent>();
}

struct NvChartRenderer::Impl {
  charts::ChartViewState state;
  PangoFontCache font_cache;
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

void NvChartRenderer::prune_resources() noexcept { impl_->font_cache.clear(); }

bool NvChartRenderer::has_spec() const noexcept { return impl_->state.has_spec(); }

const charts::ChartPalette& NvChartRenderer::palette() const noexcept { return impl_->state.palette(); }

std::optional<charts::ChartSelection> NvChartRenderer::selected() const noexcept { return impl_->state.selected(); }

bool NvChartRenderer::render(cairo_t* cr, double width, double height) noexcept {
  const charts::ChartSpecModelView* spec = impl_->state.spec();
  if (spec == nullptr) return false;
  return render_chart_impl(cr, width, height, *spec, impl_->state.palette(), &impl_->state.layout_cache(),
                           impl_->state.spec_generation(), impl_->font_cache, impl_->state.selected());
}

std::optional<charts::ChartSelection> NvChartRenderer::hit_test(double width, double height, double x,
                                                                double y) const {
  if (!std::isfinite(width) || !std::isfinite(height) || !std::isfinite(x) || !std::isfinite(y)) {
    return std::nullopt;
  }
  return impl_->state.hit_test(static_cast<float>(width), static_cast<float>(height), static_cast<float>(x),
                               static_cast<float>(y));
}

struct NvChartWidget::Impl {
  GtkWidget* drawing_area = nullptr;
  GtkEventController* click_controller = nullptr;
  gulong click_handler_id = 0u;
  NvChartRenderer renderer;
  SelectCallback on_select;

  static void on_draw(GtkDrawingArea*, cairo_t* cr, int width, int height, gpointer user_data) {
    auto* self = static_cast<Impl*>(user_data);
    if (self == nullptr || width <= 0 || height <= 0) return;
    (void)self->renderer.render(cr, static_cast<double>(width), static_cast<double>(height));
  }

  static void on_click_released(GtkGestureClick*, int, double x, double y, gpointer user_data) {
    auto* self = static_cast<Impl*>(user_data);
    if (self == nullptr || !self->on_select || self->drawing_area == nullptr) return;
    const int w = gtk_widget_get_width(self->drawing_area);
    const int h = gtk_widget_get_height(self->drawing_area);
    if (w <= 0 || h <= 0) return;
    const auto hit = self->renderer.hit_test(static_cast<double>(w), static_cast<double>(h), x, y);
    if (hit) self->on_select(*hit);
  }
};

NvChartWidget::NvChartWidget() : impl_(std::make_unique<Impl>()) {
  impl_->drawing_area = gtk_drawing_area_new();
  g_object_ref_sink(impl_->drawing_area);
  gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(impl_->drawing_area), &Impl::on_draw, impl_.get(), nullptr);
  GtkGesture* click = gtk_gesture_click_new();
  impl_->click_controller = GTK_EVENT_CONTROLLER(click);
  impl_->click_handler_id =
      g_signal_connect(click, "released", G_CALLBACK(&Impl::on_click_released), impl_.get());
  gtk_widget_add_controller(impl_->drawing_area, impl_->click_controller);
}

NvChartWidget::~NvChartWidget() {
  if (impl_ && impl_->drawing_area != nullptr) {
    if (impl_->click_controller != nullptr) {
      if (impl_->click_handler_id != 0u) {
        g_signal_handler_disconnect(impl_->click_controller, impl_->click_handler_id);
        impl_->click_handler_id = 0u;
      }
      gtk_widget_remove_controller(impl_->drawing_area, impl_->click_controller);
      impl_->click_controller = nullptr;
    }
    gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(impl_->drawing_area), nullptr, nullptr, nullptr);
    g_object_unref(impl_->drawing_area);
    impl_->drawing_area = nullptr;
  }
}

GtkWidget* NvChartWidget::widget() const noexcept { return impl_->drawing_area; }

bool NvChartWidget::set_spec_bytes(std::span<const uint8_t> spec_bytes) {
  const bool ok = impl_->renderer.set_spec_bytes(spec_bytes);
  if (impl_->drawing_area != nullptr) gtk_widget_queue_draw(impl_->drawing_area);
  return ok;
}

void NvChartWidget::set_palette(const charts::ChartPalette& palette) {
  impl_->renderer.set_palette(palette);
  if (impl_->drawing_area != nullptr) gtk_widget_queue_draw(impl_->drawing_area);
}

bool NvChartWidget::set_palette_bytes(std::span<const uint8_t> palette_bytes) {
  const bool ok = impl_->renderer.set_palette_bytes(palette_bytes);
  if (impl_->drawing_area != nullptr) gtk_widget_queue_draw(impl_->drawing_area);
  return ok;
}

void NvChartWidget::set_selected(std::optional<charts::ChartSelection> selected) {
  impl_->renderer.set_selected(selected);
  if (impl_->drawing_area != nullptr) gtk_widget_queue_draw(impl_->drawing_area);
}

void NvChartWidget::set_on_select(SelectCallback callback) { impl_->on_select = std::move(callback); }

void NvChartWidget::clear() {
  impl_->renderer.clear();
  if (impl_->drawing_area != nullptr) gtk_widget_queue_draw(impl_->drawing_area);
}

NvChartRenderer& NvChartWidget::renderer() noexcept { return impl_->renderer; }
const NvChartRenderer& NvChartWidget::renderer() const noexcept { return impl_->renderer; }

}  // namespace nv::charts_gtk
