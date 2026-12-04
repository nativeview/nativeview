// `nve.date_text` on GTK4: deterministic formatted date/timer text rendered via Pango+Cairo inside
// `NveGtkPaintFixed::snapshot` as a `GtkPaintComponent` plugin.
#include <nve/date_text/gtk/date_text_paint_component.hpp>

#include <pango/pangocairo.h>

#include <algorithm>
#include <cmath>

namespace nve::date_text_gtk {

namespace {

class GtkDateTextPaintComponent final : public nve::gtk::GtkPaintComponent {
 public:
  [[nodiscard]] uint64_t table_key() const noexcept override { return NVE_TABLE_DATE_TEXT_DESC.key; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t>, host::ResourceBinder&, host::ResourceLookup,
                     host::PaintInvalidator invalidator, bool full) override {
    state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners, invalidator, full);
  }

  bool paint(nve::gtk::GtkPaintContext& ctx, uint32_t node_id, const NveLayoutRect& content_rect) override {
    const date_text::DateTextEntry* e = state_.find(node_id);
    if (e == nullptr) return false;
    return render_date_text_to_cairo(ctx.cr, static_cast<double>(content_rect.width),
                                     static_cast<double>(content_rect.height), *e, host::current_epoch_seconds());
  }

  void clear() noexcept override { state_.clear(); }

 private:
  date_text::DateTextPaintState state_;
};

}  // namespace

bool render_date_text_to_cairo(cairo_t* cr, double width, double height, const date_text::DateTextEntry& entry,
                               int64_t now_epoch_s) noexcept {
  if (cr == nullptr || !std::isfinite(width) || !std::isfinite(height) || width <= 0.0 || height <= 0.0) return false;
  char buf[64]{};
  const std::string_view text = date_text::resolve_view(entry.start_epoch_s, entry.target_epoch_s, entry.mode,
                                                        entry.fallback, now_epoch_s, buf);
  if (text.empty()) return false;

  cairo_save(cr);
  cairo_new_path(cr);
  cairo_rectangle(cr, 0.0, 0.0, width, height);
  cairo_clip(cr);

  PangoLayout* layout = pango_cairo_create_layout(cr);
  PangoFontDescription* desc = pango_font_description_new();
  pango_font_description_set_family(desc, "sans-serif");
  pango_font_description_set_weight(desc, static_cast<PangoWeight>(std::clamp<int>(entry.font_weight, 100, 900)));
  const float fs = date_text::resolve_font_size(entry, static_cast<float>(height));
  pango_font_description_set_absolute_size(desc, static_cast<double>(fs) * PANGO_SCALE);
  pango_layout_set_font_description(layout, desc);
  pango_layout_set_text(layout, text.data(), static_cast<int>(text.size()));

  int tw = 0, th = 0;
  pango_layout_get_pixel_size(layout, &tw, &th);
  double x = 0.0;
  if (entry.text_align == NVE_TEXT_ALIGN_CENTER) {
    x = std::max(0.0, (width - static_cast<double>(tw)) * 0.5);
  } else if (entry.text_align == NVE_TEXT_ALIGN_RIGHT) {
    x = std::max(0.0, width - static_cast<double>(tw));
  }
  const double y = std::max(0.0, (height - static_cast<double>(th)) * 0.5);

  cairo_set_source_rgba(cr, entry.color.r() / 255.0, entry.color.g() / 255.0, entry.color.b() / 255.0,
                        entry.color.a() / 255.0);
  cairo_move_to(cr, x, y);
  pango_cairo_show_layout(cr, layout);

  pango_font_description_free(desc);
  g_object_unref(layout);
  cairo_restore(cr);
  return true;
}

std::unique_ptr<nve::gtk::GtkPaintComponent> make_date_text_paint_component() {
  return std::make_unique<GtkDateTextPaintComponent>();
}

}  // namespace nve::date_text_gtk
