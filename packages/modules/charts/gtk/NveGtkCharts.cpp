// `nve.chart` on GTK4: Bar/StackedBar/Line/Area/Sparkline/Treemap/Heatmap charts rendered via
// Cairo + Pango through the shared `nve::charts::draw_chart` driver as a `GtkPaintComponent`.
#include <nve/charts/chart_layout.hpp>
#include <nve/charts/gtk/charts_paint_component.hpp>
#include <nve/paint_helpers.hpp>

#include <pango/pangocairo.h>

#include <algorithm>
#include <cmath>
#include <numbers>

namespace nve::charts_gtk {

namespace {

constexpr double kPi = std::numbers::pi;

void set_rgba(cairo_t* cr, uint32_t rgba) noexcept {
  const double r = static_cast<double>(rgba & 0xFFu) / 255.0;
  const double g = static_cast<double>((rgba >> 8u) & 0xFFu) / 255.0;
  const double b = static_cast<double>((rgba >> 16u) & 0xFFu) / 255.0;
  const double a = static_cast<double>((rgba >> 24u) & 0xFFu) / 255.0;
  cairo_set_source_rgba(cr, r, g, b, a);
}

struct CairoChartBackend {
  cairo_t* cr;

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

  void draw_text(std::string_view text, float x, float y, float font_size, uint32_t rgba) noexcept {
    if (text.empty()) return;
    PangoLayout* layout = pango_cairo_create_layout(cr);
    PangoFontDescription* desc = pango_font_description_new();
    pango_font_description_set_family(desc, "sans-serif");
    pango_font_description_set_absolute_size(desc, static_cast<double>(font_size) * PANGO_SCALE);
    pango_layout_set_font_description(layout, desc);
    pango_layout_set_text(layout, text.data(), static_cast<int>(text.size()));
    set_rgba(cr, rgba);
    cairo_move_to(cr, x, y);
    pango_cairo_show_layout(cr, layout);
    pango_font_description_free(desc);
    g_object_unref(layout);
  }
};

class GtkChartsPaintComponent final : public nve::gtk::GtkPaintComponent {
 public:
  [[nodiscard]] uint64_t table_key() const noexcept override { return NVE_TABLE_CHART_DESC.key; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables&, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full) override {
    state_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                         invalidator, full);
  }

  bool paint(nve::gtk::GtkPaintContext& ctx, uint32_t node_id, const NveLayoutRect& content_rect) override {
    const charts::ChartPaintState::Entry* e = state_.find(node_id);
    if (e == nullptr || e->spec_bytes.empty()) return false;
    return render_chart_to_cairo(ctx.cr, static_cast<double>(content_rect.width),
                                 static_cast<double>(content_rect.height), e->spec_bytes, e->palette);
  }

  void clear() noexcept override { state_.clear(); }

 private:
  charts::ChartPaintState state_;
};

}  // namespace

bool render_chart_to_cairo(cairo_t* cr, double width, double height, std::span<const uint8_t> spec_bytes,
                           const charts::ChartPalette& palette) noexcept {
  if (cr == nullptr || !std::isfinite(width) || !std::isfinite(height) || width <= 0.0 || height <= 0.0) return false;
  try {
    const std::optional<charts::ChartSpecModelView> spec = charts::decode_spec_view(spec_bytes);
    if (!spec) return false;
    cairo_save(cr);
    cairo_set_antialias(cr, CAIRO_ANTIALIAS_DEFAULT);
    cairo_new_path(cr);
    cairo_rectangle(cr, 0.0, 0.0, width, height);
    cairo_clip(cr);
    CairoChartBackend backend{cr};
    const bool drawn =
        charts::draw_chart(*spec, palette, static_cast<float>(width), static_cast<float>(height), backend);
    cairo_restore(cr);
    return drawn;
  } catch (...) {
    return false;
  }
}

std::unique_ptr<nve::gtk::GtkPaintComponent> make_charts_paint_component() {
  return std::make_unique<GtkChartsPaintComponent>();
}

}  // namespace nve::charts_gtk
