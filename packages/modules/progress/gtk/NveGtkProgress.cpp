// `nve.progress` on GTK4: rounded track + determinate / timer / indeterminate capsule painted via
// Cairo inside `NveGtkPaintFixed::snapshot` as a `GtkPaintComponent` plugin.
#include <nve/progress/gtk/progress_paint_component.hpp>

#include <algorithm>
#include <cmath>
namespace nve::progress_gtk {

namespace {

class GtkProgressPaintComponent final : public nve::gtk::GtkPaintComponent {
 public:
  [[nodiscard]] uint64_t table_key() const noexcept override { return NVE_TABLE_PROGRESS_DESC.key; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool has_live_paint() const noexcept override { return state_.has_live_nodes(); }
  void invalidate_live_nodes(host::PaintInvalidator invalidator) noexcept override {
    state_.invalidate_live_nodes(invalidator);
  }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t>, host::ResourceBinder&, host::ResourceLookup,
                     host::PaintInvalidator invalidator, bool full) override {
    state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners, invalidator, full);
  }

  bool paint(nve::gtk::GtkPaintContext& ctx, uint32_t node_id, const NveLayoutRect& content_rect) override {
    const progress::ProgressEntry* e = state_.find(node_id);
    if (e == nullptr || ctx.cr == nullptr) return false;
    const bool offset = content_rect.x != 0.0f || content_rect.y != 0.0f;
    if (offset) {
      cairo_save(ctx.cr);
      cairo_translate(ctx.cr, static_cast<double>(content_rect.x), static_cast<double>(content_rect.y));
    }
    const bool ok = render_progress_to_cairo(ctx.cr, static_cast<double>(content_rect.width),
                                             static_cast<double>(content_rect.height), *e,
                                             host::current_epoch_seconds());
    if (offset) cairo_restore(ctx.cr);
    return ok;
  }

  void clear() noexcept override { state_.clear(); }

 private:
  progress::ProgressPaintState state_;
};

}  // namespace

bool render_progress_to_cairo(cairo_t* cr, double width, double height, const progress::ProgressEntry& entry,
                              int64_t now_epoch_s) noexcept {
  if (cr == nullptr || !std::isfinite(width) || !std::isfinite(height)) return false;
  const std::optional<progress::ProgressBarGeometry> geom =
      progress::compute_geometry(entry, static_cast<float>(width), static_cast<float>(height), now_epoch_s);
  if (!geom) return false;

  cairo_save(cr);
  cairo_set_antialias(cr, CAIRO_ANTIALIAS_DEFAULT);
  cairo_new_path(cr);
  cairo_rectangle(cr, 0.0, 0.0, width, height);
  cairo_clip(cr);

  const auto arc = [cr](double cx, double cy, double rr, double a0, double a1) {
    cairo_arc(cr, cx, cy, rr, a0, a1);
  };
  cairo_new_path(cr);
  cairo_new_sub_path(cr);
  host::trace_rounded_rect(0.0, geom->bar_y, width, geom->bar_h, geom->radius, arc);
  cairo_close_path(cr);
  cairo_set_source_rgba(cr, geom->track.r() / 255.0, geom->track.g() / 255.0, geom->track.b() / 255.0,
                        geom->track.a() / 255.0);
  cairo_fill_preserve(cr);

  if (geom->has_segment && geom->seg_w > 0.0f) {
    cairo_clip(cr);
    cairo_new_path(cr);
    cairo_new_sub_path(cr);
    host::trace_rounded_rect(geom->seg_x, geom->bar_y, geom->seg_w, geom->bar_h, geom->radius, arc);
    cairo_close_path(cr);
    cairo_set_source_rgba(cr, geom->fg.r() / 255.0, geom->fg.g() / 255.0, geom->fg.b() / 255.0, geom->fg.a() / 255.0);
    cairo_fill(cr);
  } else {
    cairo_new_path(cr);
  }

  cairo_restore(cr);
  return true;
}

std::unique_ptr<nve::gtk::GtkPaintComponent> make_progress_paint_component() {
  return std::make_unique<GtkProgressPaintComponent>();
}

}  // namespace nve::progress_gtk
