// `nve.gauge` on GTK4: circular arc rings and linear bars painted via Cairo + Pango inside
// `NveGtkPaintFixed::snapshot` as a `GtkPaintComponent` plugin.
#include <nve/gauge/gtk/gauge_paint_component.hpp>

#include <pango/pangocairo.h>

#include <algorithm>
#include <cmath>
#include <numbers>

namespace nve::gauge_gtk {

namespace {

constexpr double kPi = std::numbers::pi;

void draw_centered_text(cairo_t* cr, double w, double h, std::string_view text, float font_size,
                        host::Rgba color) noexcept {
  if (text.empty()) return;
  PangoLayout* layout = pango_cairo_create_layout(cr);
  PangoFontDescription* desc = pango_font_description_new();
  pango_font_description_set_family(desc, "sans-serif");
  pango_font_description_set_weight(desc, PANGO_WEIGHT_SEMIBOLD);
  pango_font_description_set_absolute_size(desc, static_cast<double>(font_size) * PANGO_SCALE);
  pango_layout_set_font_description(layout, desc);
  pango_layout_set_text(layout, text.data(), static_cast<int>(text.size()));
  int tw = 0, th = 0;
  pango_layout_get_pixel_size(layout, &tw, &th);
  cairo_set_source_rgba(cr, color.r() / 255.0, color.g() / 255.0, color.b() / 255.0, color.a() / 255.0);
  cairo_move_to(cr, (w - static_cast<double>(tw)) * 0.5, (h - static_cast<double>(th)) * 0.5);
  pango_cairo_show_layout(cr, layout);
  pango_font_description_free(desc);
  g_object_unref(layout);
}

class GtkGaugePaintComponent final : public nve::gtk::GtkPaintComponent {
 public:
  [[nodiscard]] uint64_t table_key() const noexcept override { return NVE_TABLE_GAUGE_DESC.key; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t>, host::ResourceBinder&, host::ResourceLookup,
                     host::PaintInvalidator invalidator, bool full) override {
    state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners, invalidator, full);
  }

  bool paint(nve::gtk::GtkPaintContext& ctx, uint32_t node_id, const NveLayoutRect& content_rect) override {
    const gauge::GaugeEntry* e = state_.find(node_id);
    if (e == nullptr) return false;
    return render_gauge_to_cairo(ctx.cr, static_cast<double>(content_rect.width),
                                 static_cast<double>(content_rect.height), *e);
  }

  void clear() noexcept override { state_.clear(); }

 private:
  gauge::GaugePaintState state_;
};

}  // namespace

bool render_gauge_to_cairo(cairo_t* cr, double width, double height, const gauge::GaugeEntry& entry) noexcept {
  if (cr == nullptr || !std::isfinite(width) || !std::isfinite(height)) return false;
  const std::optional<gauge::GaugeVisual> vis =
      gauge::compute_visual(entry, static_cast<float>(width), static_cast<float>(height));
  if (!vis) return false;

  cairo_save(cr);
  cairo_set_antialias(cr, CAIRO_ANTIALIAS_DEFAULT);
  cairo_new_path(cr);
  cairo_rectangle(cr, 0.0, 0.0, width, height);
  cairo_clip(cr);

  if (vis->circular) {
    cairo_set_line_width(cr, vis->stroke_w);
    cairo_set_line_cap(cr, CAIRO_LINE_CAP_ROUND);
    cairo_new_path(cr);
    cairo_arc(cr, vis->cx, vis->cy, vis->radius, 0.0, 2.0 * kPi);
    cairo_set_source_rgba(cr, vis->track.r() / 255.0, vis->track.g() / 255.0, vis->track.b() / 255.0,
                          vis->track.a() / 255.0);
    cairo_stroke(cr);

    if (vis->fraction > 0.0f) {
      const double start = -0.5 * kPi;
      const double end = start + static_cast<double>(vis->fraction) * 2.0 * kPi;
      cairo_new_path(cr);
      cairo_arc(cr, vis->cx, vis->cy, vis->radius, start, end);
      cairo_set_source_rgba(cr, vis->fg.r() / 255.0, vis->fg.g() / 255.0, vis->fg.b() / 255.0, vis->fg.a() / 255.0);
      cairo_stroke(cr);
    }
    if (!entry.value_text.empty()) {
      draw_centered_text(cr, width, height, entry.value_text, vis->font_size, vis->text_color);
    }
  } else {
    const auto arc = [cr](double cx, double cy, double rr, double a0, double a1) {
      cairo_arc(cr, cx, cy, rr, a0, a1);
    };
    cairo_new_path(cr);
    cairo_new_sub_path(cr);
    host::trace_rounded_rect(0.0, vis->bar_y, width, vis->bar_h, vis->bar_r, arc);
    cairo_close_path(cr);
    cairo_set_source_rgba(cr, vis->track.r() / 255.0, vis->track.g() / 255.0, vis->track.b() / 255.0,
                          vis->track.a() / 255.0);
    cairo_fill_preserve(cr);
    if (vis->fill_w > 0.0f) {
      cairo_clip(cr);
      cairo_new_path(cr);
      cairo_new_sub_path(cr);
      host::trace_rounded_rect(0.0, vis->bar_y, vis->fill_w, vis->bar_h, vis->bar_r, arc);
      cairo_close_path(cr);
      cairo_set_source_rgba(cr, vis->fg.r() / 255.0, vis->fg.g() / 255.0, vis->fg.b() / 255.0, vis->fg.a() / 255.0);
      cairo_fill(cr);
    } else {
      cairo_new_path(cr);
    }
  }

  cairo_restore(cr);
  return true;
}

std::unique_ptr<nve::gtk::GtkPaintComponent> make_gauge_paint_component() {
  return std::make_unique<GtkGaugePaintComponent>();
}

}  // namespace nve::gauge_gtk
