// `nv.date_text` on GTK4: deterministic formatted date/timer text rendered via Pango+Cairo inside
// `NvGtkPaintFixed::snapshot` as a `GtkPaintComponent` plugin.
#include <nv/date_text/gtk/paint_component.hpp>

#include <pango/pangocairo.h>

#include <algorithm>
#include <cmath>
#include <limits>
#include <vector>

namespace nv::date_text_gtk {

namespace {

class FontCache {
 public:
  ~FontCache() { clear(); }
  [[nodiscard]] PangoFontDescription* get(float font_size, PangoWeight weight) {
    const int sq = std::max(4, static_cast<int>(std::lround(static_cast<double>(font_size) * 4.0)));
    for (const auto& e : entries_) {
      if (e.size_q == sq && e.weight == weight) return e.desc;
    }
    PangoFontDescription* d = pango_font_description_new();
    pango_font_description_set_family(d, "sans-serif");
    pango_font_description_set_weight(d, weight);
    pango_font_description_set_absolute_size(d, (static_cast<double>(sq) / 4.0) * PANGO_SCALE);
    if (entries_.size() >= 16u) clear();
    entries_.push_back({sq, weight, d});
    return d;
  }
  void clear() noexcept {
    for (const auto& e : entries_) pango_font_description_free(e.desc);
    entries_.clear();
  }

 private:
  struct Entry { int size_q = 0; PangoWeight weight = PANGO_WEIGHT_NORMAL; PangoFontDescription* desc = nullptr; };
  std::vector<Entry> entries_;
};

bool render_date_text_impl(cairo_t* cr, double width, double height, const date_text::DateTextEntry& entry,
                           int64_t now_epoch_s, FontCache* cache) noexcept {
  constexpr double kMaxFloat = static_cast<double>(std::numeric_limits<float>::max());
  if (cr == nullptr || !std::isfinite(width) || !std::isfinite(height) || width <= 0.0 || height <= 0.0 ||
      width > kMaxFloat || height > kMaxFloat) {
    return false;
  }
  char buf[64]{};
  const std::string_view text = date_text::resolve_view(entry.start_epoch_s, entry.target_epoch_s, entry.mode,
                                                        entry.fallback, now_epoch_s, buf);
  if (text.empty()) return false;

  cairo_save(cr);
  cairo_new_path(cr);
  cairo_rectangle(cr, 0.0, 0.0, width, height);
  cairo_clip(cr);

  PangoLayout* layout = pango_cairo_create_layout(cr);
  const auto weight = static_cast<PangoWeight>(std::clamp<int>(entry.font_weight, 100, 900));
  const float fs = date_text::resolve_font_size(entry, static_cast<float>(height));
  PangoFontDescription* owned = nullptr;
  PangoFontDescription* desc = nullptr;
  if (cache != nullptr) {
    desc = cache->get(fs, weight);
  } else {
    owned = pango_font_description_new();
    pango_font_description_set_family(owned, "sans-serif");
    pango_font_description_set_weight(owned, weight);
    pango_font_description_set_absolute_size(owned, static_cast<double>(fs) * PANGO_SCALE);
    desc = owned;
  }
  pango_layout_set_font_description(layout, desc);
  pango_layout_set_text(layout, text.data(), static_cast<int>(text.size()));

  int tw = 0, th = 0;
  pango_layout_get_pixel_size(layout, &tw, &th);
  double x = 0.0;
  if (entry.text_align == NV_TEXT_ALIGN_CENTER) {
    x = std::max(0.0, (width - static_cast<double>(tw)) * 0.5);
  } else if (entry.text_align == NV_TEXT_ALIGN_RIGHT || entry.text_align == NV_TEXT_ALIGN_END) {
    x = std::max(0.0, width - static_cast<double>(tw));
  }
  const double y = std::max(0.0, (height - static_cast<double>(th)) * 0.5);

  cairo_set_source_rgba(cr, entry.color.r() / 255.0, entry.color.g() / 255.0, entry.color.b() / 255.0,
                        entry.color.a() / 255.0);
  cairo_move_to(cr, x, y);
  pango_cairo_show_layout(cr, layout);

  if (owned != nullptr) pango_font_description_free(owned);
  g_object_unref(layout);
  cairo_restore(cr);
  return true;
}

class GtkDateTextPaintComponent final : public nv::gtk::GtkPaintComponent {
 public:
  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_DATE_TEXT_DESC.key; }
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

  bool paint(nv::gtk::GtkPaintContext& ctx, uint32_t node_id, const NvLayoutRect& content_rect) override {
    if (ctx.cr == nullptr || !std::isfinite(content_rect.x) || !std::isfinite(content_rect.y) ||
        !std::isfinite(content_rect.width) || !std::isfinite(content_rect.height) || content_rect.width <= 0.0f ||
        content_rect.height <= 0.0f) {
      return false;
    }
    const date_text::DateTextEntry* e = state_.find(node_id);
    if (e == nullptr) return false;
    const bool offset = content_rect.x != 0.0f || content_rect.y != 0.0f;
    if (offset) {
      cairo_save(ctx.cr);
      cairo_translate(ctx.cr, static_cast<double>(content_rect.x), static_cast<double>(content_rect.y));
    }
    const bool ok = render_date_text_impl(ctx.cr, static_cast<double>(content_rect.width),
                                          static_cast<double>(content_rect.height), *e, host::current_epoch_seconds(),
                                          &fonts_);
    if (offset) cairo_restore(ctx.cr);
    return ok;
  }

  void clear() noexcept override { state_.clear(); }
  void prune_resources() noexcept override { fonts_.clear(); }

 private:
  date_text::DateTextPaintState state_;
  FontCache fonts_;
};

}  // namespace

bool render_date_text_to_cairo(cairo_t* cr, double width, double height, const date_text::DateTextEntry& entry,
                               int64_t now_epoch_s) noexcept {
  return render_date_text_impl(cr, width, height, entry, now_epoch_s, nullptr);
}

std::unique_ptr<nv::gtk::GtkPaintComponent> make_date_text_paint_component() {
  return std::make_unique<GtkDateTextPaintComponent>();
}

}  // namespace nv::date_text_gtk
