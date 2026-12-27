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

struct CairoSaveGuard {
  cairo_t* cr = nullptr;
  explicit CairoSaveGuard(cairo_t* c) noexcept : cr(c) {
    if (cr != nullptr) cairo_save(cr);
  }
  ~CairoSaveGuard() noexcept {
    if (cr != nullptr) cairo_restore(cr);
  }
  CairoSaveGuard(const CairoSaveGuard&) = delete;
  CairoSaveGuard& operator=(const CairoSaveGuard&) = delete;
};

struct PangoLayoutGuard {
  PangoLayout* p = nullptr;
  explicit PangoLayoutGuard(PangoLayout* l) noexcept : p(l) {}
  ~PangoLayoutGuard() noexcept {
    if (p != nullptr) g_object_unref(p);
  }
  PangoLayoutGuard(const PangoLayoutGuard&) = delete;
  PangoLayoutGuard& operator=(const PangoLayoutGuard&) = delete;
};

struct PangoFontDescGuard {
  PangoFontDescription* p = nullptr;
  explicit PangoFontDescGuard(PangoFontDescription* d = nullptr) noexcept : p(d) {}
  ~PangoFontDescGuard() noexcept {
    if (p != nullptr) pango_font_description_free(p);
  }
  PangoFontDescGuard(const PangoFontDescGuard&) = delete;
  PangoFontDescGuard& operator=(const PangoFontDescGuard&) = delete;
  [[nodiscard]] PangoFontDescription* release() noexcept {
    PangoFontDescription* out = p;
    p = nullptr;
    return out;
  }
};

class FontCache {
 public:
  FontCache() = default;
  ~FontCache() { clear(); }
  FontCache(const FontCache&) = delete;
  FontCache& operator=(const FontCache&) = delete;
  FontCache(FontCache&&) = delete;
  FontCache& operator=(FontCache&&) = delete;

  [[nodiscard]] PangoFontDescription* get(float font_size, PangoWeight weight) {
    const float clamped =
        std::isfinite(font_size) ? std::clamp(font_size, date_text::kMinFontSizePx, date_text::kMaxFontSizePx) : 16.0f;
    const int sq = std::max(4, static_cast<int>(std::lround(static_cast<double>(clamped) * 4.0)));
    for (const auto& e : entries_) {
      if (e.size_q == sq && e.weight == weight) return e.desc;
    }
    PangoFontDescGuard d(pango_font_description_new());
    if (d.p == nullptr) return nullptr;
    pango_font_description_set_family(d.p, "sans-serif");
    pango_font_description_set_weight(d.p, weight);
    pango_font_description_set_absolute_size(d.p, (static_cast<double>(sq) / 4.0) * PANGO_SCALE);
    if (entries_.size() >= 16u) clear();
    PangoFontDescription* raw = d.p;
    entries_.push_back({sq, weight, raw});
    (void)d.release();
    return raw;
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
  if (cr == nullptr || cairo_status(cr) != CAIRO_STATUS_SUCCESS || !std::isfinite(width) || !std::isfinite(height) ||
      width <= 0.0 || height <= 0.0 || width > kMaxFloat || height > kMaxFloat) {
    return false;
  }
  char buf[128]{};
  const std::string_view text =
      date_text::resolve_view(entry.start_epoch_s, entry.target_epoch_s, entry.mode, entry.relative_style,
                              entry.time_zone, entry.locale, entry.fallback, now_epoch_s, buf);
  if (text.empty() || text.size() > static_cast<size_t>(std::numeric_limits<int>::max())) return false;

  try {
    CairoSaveGuard save(cr);
    cairo_new_path(cr);
    cairo_rectangle(cr, 0.0, 0.0, width, height);
    cairo_clip(cr);

    PangoLayoutGuard layout(pango_cairo_create_layout(cr));
    if (layout.p == nullptr) return false;
    const auto weight = static_cast<PangoWeight>(std::clamp<int>(entry.font_weight, 100, 900));
    const float fs = date_text::resolve_font_size(entry, static_cast<float>(height));
    PangoFontDescGuard owned;
    PangoFontDescription* desc = nullptr;
    if (cache != nullptr) {
      desc = cache->get(fs, weight);
    } else {
      owned.p = pango_font_description_new();
      if (owned.p == nullptr) return false;
      pango_font_description_set_family(owned.p, "sans-serif");
      pango_font_description_set_weight(owned.p, weight);
      pango_font_description_set_absolute_size(owned.p, static_cast<double>(fs) * PANGO_SCALE);
      desc = owned.p;
    }
    if (desc == nullptr) return false;
    pango_layout_set_font_description(layout.p, desc);
    pango_layout_set_text(layout.p, text.data(), static_cast<int>(text.size()));

    int tw = 0, th = 0;
    pango_layout_get_pixel_size(layout.p, &tw, &th);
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
    pango_cairo_show_layout(cr, layout.p);
    return cairo_status(cr) == CAIRO_STATUS_SUCCESS;
  } catch (...) {
    return false;
  }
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
    if (ctx.cr == nullptr || cairo_status(ctx.cr) != CAIRO_STATUS_SUCCESS || !std::isfinite(content_rect.x) ||
        !std::isfinite(content_rect.y) || !std::isfinite(content_rect.width) || !std::isfinite(content_rect.height) ||
        content_rect.width <= 0.0f || content_rect.height <= 0.0f) {
      return false;
    }
    const date_text::DateTextEntry* e = state_.find(node_id);
    if (e == nullptr) return false;
    const bool offset = content_rect.x != 0.0f || content_rect.y != 0.0f;
    if (offset) {
      CairoSaveGuard save(ctx.cr);
      cairo_translate(ctx.cr, static_cast<double>(content_rect.x), static_cast<double>(content_rect.y));
      return render_date_text_impl(ctx.cr, static_cast<double>(content_rect.width),
                                   static_cast<double>(content_rect.height), *e, host::current_epoch_seconds(),
                                   &fonts_);
    }
    return render_date_text_impl(ctx.cr, static_cast<double>(content_rect.width),
                                 static_cast<double>(content_rect.height), *e, host::current_epoch_seconds(), &fonts_);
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
