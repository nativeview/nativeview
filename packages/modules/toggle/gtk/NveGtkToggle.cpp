// `nve.toggle` on GTK4: rounded capsule track + circular thumb painted via Cairo inside
// `NveGtkPaintFixed::snapshot` as a `GtkPaintComponent` plugin.
#include <nve/toggle/gtk/toggle_paint_component.hpp>

#include <algorithm>
#include <cmath>
#include <numbers>

namespace nve::toggle_gtk {

namespace {

constexpr double kPi = std::numbers::pi;

class GtkTogglePaintComponent final : public nve::gtk::GtkPaintComponent {
 public:
  [[nodiscard]] uint64_t table_key() const noexcept override { return NVE_TABLE_TOGGLE_DESC.key; }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t>, host::ResourceBinder&, host::ResourceLookup,
                     host::PaintInvalidator invalidator, bool full) override {
    state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners, invalidator, full);
  }

  bool paint(nve::gtk::GtkPaintContext& ctx, uint32_t node_id, const NveLayoutRect& content_rect) override {
    const toggle::ToggleEntry* e = state_.find(node_id);
    if (e == nullptr || ctx.cr == nullptr) return false;
    const bool offset = content_rect.x != 0.0f || content_rect.y != 0.0f;
    if (offset) {
      cairo_save(ctx.cr);
      cairo_translate(ctx.cr, static_cast<double>(content_rect.x), static_cast<double>(content_rect.y));
    }
    const bool ok = render_toggle_to_cairo(ctx.cr, static_cast<double>(content_rect.width),
                                           static_cast<double>(content_rect.height), *e);
    if (offset) cairo_restore(ctx.cr);
    return ok;
  }

  void clear() noexcept override { state_.clear(); }

 private:
  toggle::TogglePaintState state_;
};

}  // namespace

bool render_toggle_to_cairo(cairo_t* cr, double width, double height, const toggle::ToggleEntry& entry) noexcept {
  if (cr == nullptr || !std::isfinite(width) || !std::isfinite(height)) return false;
  const std::optional<toggle::ToggleGeometry> geom =
      toggle::compute_geometry(entry, static_cast<float>(width), static_cast<float>(height));
  if (!geom) return false;

  cairo_save(cr);
  cairo_set_antialias(cr, CAIRO_ANTIALIAS_DEFAULT);
  cairo_new_path(cr);
  cairo_rectangle(cr, 0.0, 0.0, width, height);
  cairo_clip(cr);

  cairo_new_path(cr);
  cairo_new_sub_path(cr);
  host::trace_rounded_rect(geom->track_x, geom->track_y, geom->track_w, geom->track_h, geom->radius,
                           [cr](double cx, double cy, double rr, double a0, double a1) {
                             cairo_arc(cr, cx, cy, rr, a0, a1);
                           });
  cairo_close_path(cr);
  cairo_set_source_rgba(cr, geom->track_color.r() / 255.0, geom->track_color.g() / 255.0,
                        geom->track_color.b() / 255.0, geom->track_color.a() / 255.0);
  cairo_fill(cr);

  cairo_new_path(cr);
  cairo_arc(cr, geom->thumb_cx, geom->thumb_cy, geom->thumb_r, 0.0, 2.0 * kPi);
  cairo_set_source_rgba(cr, geom->thumb_color.r() / 255.0, geom->thumb_color.g() / 255.0,
                        geom->thumb_color.b() / 255.0, geom->thumb_color.a() / 255.0);
  cairo_fill(cr);

  cairo_restore(cr);
  return true;
}

std::unique_ptr<nve::gtk::GtkPaintComponent> make_toggle_paint_component() {
  return std::make_unique<GtkTogglePaintComponent>();
}

}  // namespace nve::toggle_gtk
