// `nv.svg` on GTK4: flat `nv.res.svg_picture` replayed onto cairo paths (`cairo_curve_to`, with
// quadratics raised to exact cubics; `cairo_set_fill_rule` for even-odd / winding) as a
// `GtkPaintComponent` plugin.
#include <nv/svg/gtk/paint_component.hpp>
#include <nv/svg/paint_state.hpp>

#include <algorithm>
#include <cmath>

namespace nv::svg_gtk {

namespace {

void set_color(cairo_t* cr, svg::SvgColor c) noexcept {
  cairo_set_source_rgba(cr, c.r / 255.0, c.g / 255.0, c.b / 255.0, c.a / 255.0);
}

/// `nv::svg::draw_picture` backend: one cairo path per shape in `viewBox` space under the CTM.
struct CairoPathBackend {
  cairo_t* cr;

  void transform(const svg::Transform& t) noexcept {
    cairo_translate(cr, t.tx, t.ty);
    cairo_scale(cr, t.mirror ? -t.scale : t.scale, t.scale);
  }
  void move_to(float x, float y) noexcept { cairo_move_to(cr, x, y); }
  void line_to(float x, float y) noexcept { cairo_line_to(cr, x, y); }
  void quad_to(float cx, float cy, float x, float y) noexcept {
    // Degree elevation: a quadratic (p0, c, p) is exactly the cubic (p0, p0 + 2/3 (c - p0), p + 2/3 (c - p)).
    double x0 = 0.0, y0 = 0.0;
    cairo_get_current_point(cr, &x0, &y0);
    cairo_curve_to(cr, x0 + 2.0 / 3.0 * (cx - x0), y0 + 2.0 / 3.0 * (cy - y0), x + 2.0 / 3.0 * (cx - x),
                   y + 2.0 / 3.0 * (cy - y), x, y);
  }
  void cubic_to(float c1x, float c1y, float c2x, float c2y, float x, float y) noexcept {
    cairo_curve_to(cr, c1x, c1y, c2x, c2y, x, y);
  }
  void close() noexcept { cairo_close_path(cr); }
  void paint(const svg::ShapePaint& p) noexcept {
    if (p.fill) {
      cairo_set_fill_rule(cr, p.even_odd ? CAIRO_FILL_RULE_EVEN_ODD : CAIRO_FILL_RULE_WINDING);
      set_color(cr, *p.fill);
      cairo_fill_preserve(cr);
    }
    if (p.stroke) {
      set_color(cr, *p.stroke);
      cairo_set_line_width(cr, p.stroke_width);
      const cairo_line_cap_t cap = p.stroke_cap == svg::StrokeCap::Butt
                                       ? CAIRO_LINE_CAP_BUTT
                                       : (p.stroke_cap == svg::StrokeCap::Square ? CAIRO_LINE_CAP_SQUARE : CAIRO_LINE_CAP_ROUND);
      const cairo_line_join_t join = p.stroke_join == svg::StrokeJoin::Miter
                                         ? CAIRO_LINE_JOIN_MITER
                                         : (p.stroke_join == svg::StrokeJoin::Bevel ? CAIRO_LINE_JOIN_BEVEL : CAIRO_LINE_JOIN_ROUND);
      cairo_set_line_cap(cr, cap);
      cairo_set_line_join(cr, join);
      cairo_stroke_preserve(cr);
    }
    reset();
  }
  void reset() noexcept { cairo_new_path(cr); }
};

class GtkSvgPaintComponent final : public nv::gtk::GtkPaintComponent {
 public:
  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_SVG_DESC.key; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full) override {
    state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                         invalidator, full);
  }

  bool paint(nv::gtk::GtkPaintContext& ctx, uint32_t node_id, const NvLayoutRect& content_rect) override {
    const svg::SvgPaintState::Entry* e = state_.find(node_id);
    if (e == nullptr || e->bytes.empty()) return false;
    return render_svg_to_cairo(ctx.cr, static_cast<double>(content_rect.width),
                               static_cast<double>(content_rect.height), e->bytes, e->tint, e->mirror);
  }

  void clear() noexcept override { state_.clear(); }

 private:
  svg::SvgPaintState state_;
};

}  // namespace

bool render_svg_to_cairo(cairo_t* cr, double width, double height, std::span<const uint8_t> bytes,
                         std::optional<uint32_t> tint, bool mirror_horizontal) noexcept {
  if (cr == nullptr || !std::isfinite(width) || !std::isfinite(height)) return false;
  cairo_save(cr);
  cairo_new_path(cr);
  cairo_set_antialias(cr, CAIRO_ANTIALIAS_DEFAULT);
  cairo_rectangle(cr, 0.0, 0.0, std::max(0.0, width), std::max(0.0, height));
  cairo_clip(cr);
  CairoPathBackend backend{cr};
  const bool drawn = svg::draw_picture(bytes, static_cast<float>(width), static_cast<float>(height), tint, backend,
                                       mirror_horizontal);
  cairo_restore(cr);
  return drawn;
}

std::unique_ptr<nv::gtk::GtkPaintComponent> make_svg_paint_component() {
  return std::make_unique<GtkSvgPaintComponent>();
}

}  // namespace nv::svg_gtk
