// `nv.svg` on GTK4: flat `nv.res.svg_picture` replayed onto cairo paths (`cairo_curve_to`, with
// quadratics raised to exact cubics; `cairo_set_fill_rule` for even-odd / winding; linear and
// radial gradients, stroke dashes, nested clip scopes, and isolated opacity/blur/shadow layers)
// as a `GtkPaintComponent` plugin.
#include <nv/svg/filter.hpp>
#include <nv/svg/gtk/paint_component.hpp>
#include <nv/svg/paint_state.hpp>

#include <algorithm>
#include <array>
#include <cmath>
#include <vector>

namespace nv::svg_gtk {

namespace {

void set_color(cairo_t* cr, svg::SvgColor c) noexcept {
  cairo_set_source_rgba(cr, c.r / 255.0, c.g / 255.0, c.b / 255.0, c.a / 255.0);
}

cairo_pattern_t* create_cairo_gradient(const svg::GradientPaint& g) noexcept {
  if (!g.valid()) return nullptr;
  cairo_matrix_t inv_m{};
  const bool has_transform = !g.transform.is_identity();
  if (has_transform) {
    // Cairo maps user-space -> pattern-space, which is the inverse of SVG `gradientTransform`.
    cairo_matrix_init(&inv_m, g.transform.a, g.transform.b, g.transform.c, g.transform.d, g.transform.e,
                      g.transform.f);
    if (cairo_matrix_invert(&inv_m) != CAIRO_STATUS_SUCCESS) return nullptr;
  }
  if (svg::is_degenerate_gradient(g)) {
    const svg::SvgColor c = g.stops[g.stop_count - 1u].color;
    return cairo_pattern_create_rgba(c.r / 255.0, c.g / 255.0, c.b / 255.0, c.a / 255.0);
  }
  cairo_pattern_t* pat = (g.kind == svg::GradientKind::Linear)
                             ? cairo_pattern_create_linear(g.x1, g.y1, g.x2, g.y2)
                             : cairo_pattern_create_radial(g.fx, g.fy, g.fr, g.cx, g.cy, g.r);
  if (pat == nullptr || cairo_pattern_status(pat) != CAIRO_STATUS_SUCCESS) {
    if (pat != nullptr) cairo_pattern_destroy(pat);
    return nullptr;
  }
  for (uint8_t i = 0u; i < g.stop_count; ++i) {
    const auto& s = g.stops[i];
    cairo_pattern_add_color_stop_rgba(pat, s.offset, s.color.r / 255.0, s.color.g / 255.0, s.color.b / 255.0,
                                      s.color.a / 255.0);
  }
  const cairo_extend_t ext = g.spread == svg::SpreadMethod::Reflect
                                 ? CAIRO_EXTEND_REFLECT
                                 : (g.spread == svg::SpreadMethod::Repeat ? CAIRO_EXTEND_REPEAT : CAIRO_EXTEND_PAD);
  cairo_pattern_set_extend(pat, ext);
  if (has_transform) {
    cairo_pattern_set_matrix(pat, &inv_m);
  }
  return pat;
}

struct CairoLayerFrame {
  svg::LayerSpec spec{};
  cairo_t* parent_cr = nullptr;
  cairo_surface_t* off_surface = nullptr;
  cairo_t* off_cr = nullptr;
  int pad_px_x = 0;
  int pad_px_y = 0;
  int width_px = 0;
  int height_px = 0;
  bool simple_group = false;
};

/// `nv::svg::draw_picture` backend: one cairo path per shape in `viewBox` space under the CTM.
struct CairoPathBackend {
  cairo_t* cr;
  double target_w = 0.0;
  double target_h = 0.0;
  svg::Transform xform{};
  double dev_sx = 1.0;
  double dev_sy = 1.0;
  std::vector<CairoLayerFrame> layers;

  void transform(const svg::Transform& t) noexcept {
    xform = t;
    cairo_matrix_t m;
    cairo_get_matrix(cr, &m);
    const double sx = std::hypot(m.xx, m.yx);
    const double sy = std::hypot(m.xy, m.yy);
    dev_sx = (std::isfinite(sx) && sx > 0.01) ? std::clamp(sx, 0.25, 8.0) : 1.0;
    dev_sy = (std::isfinite(sy) && sy > 0.01) ? std::clamp(sy, 0.25, 8.0) : 1.0;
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
    if (p.fill || p.fill_gradient) {
      cairo_set_fill_rule(cr, p.even_odd ? CAIRO_FILL_RULE_EVEN_ODD : CAIRO_FILL_RULE_WINDING);
      if (p.fill) {
        set_color(cr, *p.fill);
        cairo_fill_preserve(cr);
      } else if (p.fill_gradient) {
        if (cairo_pattern_t* pat = create_cairo_gradient(*p.fill_gradient)) {
          cairo_set_source(cr, pat);
          cairo_fill_preserve(cr);
          cairo_pattern_destroy(pat);
        }
      }
    }
    if (p.has_stroke()) {
      cairo_set_line_width(cr, p.stroke_width);
      const cairo_line_cap_t cap =
          p.stroke_cap == svg::StrokeCap::Butt
              ? CAIRO_LINE_CAP_BUTT
              : (p.stroke_cap == svg::StrokeCap::Square ? CAIRO_LINE_CAP_SQUARE : CAIRO_LINE_CAP_ROUND);
      const cairo_line_join_t join =
          p.stroke_join == svg::StrokeJoin::Miter
              ? CAIRO_LINE_JOIN_MITER
              : (p.stroke_join == svg::StrokeJoin::Bevel ? CAIRO_LINE_JOIN_BEVEL : CAIRO_LINE_JOIN_ROUND);
      cairo_set_line_cap(cr, cap);
      cairo_set_line_join(cr, join);
      if (p.dash.active()) {
        std::array<double, svg::kMaxDashIntervals> dashes{};
        for (uint8_t i = 0u; i < p.dash.count; ++i) dashes[i] = static_cast<double>(p.dash.intervals[i]);
        cairo_set_dash(cr, dashes.data(), static_cast<int>(p.dash.count), static_cast<double>(p.dash.offset));
      } else {
        cairo_set_dash(cr, nullptr, 0, 0.0);
      }
      if (p.stroke) {
        set_color(cr, *p.stroke);
        cairo_stroke_preserve(cr);
      } else if (p.stroke_gradient) {
        if (cairo_pattern_t* pat = create_cairo_gradient(*p.stroke_gradient)) {
          cairo_set_source(cr, pat);
          cairo_stroke_preserve(cr);
          cairo_pattern_destroy(pat);
        }
      }
    }
    reset();
  }
  void reset() noexcept { cairo_new_path(cr); }

  void push_clip(bool even_odd) noexcept {
    cairo_save(cr);
    cairo_set_fill_rule(cr, even_odd ? CAIRO_FILL_RULE_EVEN_ODD : CAIRO_FILL_RULE_WINDING);
    cairo_clip(cr);
  }
  void pop_clip() noexcept {
    cairo_restore(cr);
    cairo_new_path(cr);
  }

  void push_layer(const svg::LayerSpec& spec) noexcept {
    if (!spec.has_blur() && !spec.has_shadow() && !spec.has_morphology()) {
      cairo_save(cr);
      cairo_push_group(cr);
      layers.push_back(CairoLayerFrame{spec, cr, nullptr, nullptr, 0, 0, 0, 0, true});
      return;
    }

    const svg::filter::LayerBounds lb =
        svg::filter::compute_layer_bounds(spec, target_w, target_h, dev_sx, dev_sy, xform.scale);
    const int pad_px_x = lb.pad_px_x;
    const int pad_px_y = lb.pad_px_y;
    const int w_px = lb.width_px;
    const int h_px = lb.height_px;

    cairo_surface_t* surf = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, w_px, h_px);
    if (surf == nullptr || cairo_surface_status(surf) != CAIRO_STATUS_SUCCESS) {
      if (surf != nullptr) cairo_surface_destroy(surf);
      cairo_save(cr);
      cairo_push_group(cr);
      layers.push_back(CairoLayerFrame{spec, cr, nullptr, nullptr, 0, 0, 0, 0, true});
      return;
    }
    cairo_t* off_cr = cairo_create(surf);
    cairo_set_antialias(off_cr, CAIRO_ANTIALIAS_DEFAULT);
    cairo_translate(off_cr, static_cast<double>(pad_px_x), static_cast<double>(pad_px_y));
    cairo_scale(off_cr, dev_sx, dev_sy);
    cairo_translate(off_cr, xform.tx, xform.ty);
    cairo_scale(off_cr, xform.mirror ? -xform.scale : xform.scale, xform.scale);

    layers.push_back(CairoLayerFrame{spec, cr, surf, off_cr, pad_px_x, pad_px_y, w_px, h_px, false});
    cr = off_cr;
  }

  void pop_layer() noexcept {
    if (layers.empty()) return;
    CairoLayerFrame frame = layers.back();
    layers.pop_back();
    if (frame.simple_group || frame.off_surface == nullptr) {
      cairo_pop_group_to_source(cr);
      cairo_paint_with_alpha(cr, std::clamp(static_cast<double>(frame.spec.opacity), 0.0, 1.0));
      cairo_restore(cr);
      return;
    }

    cairo_destroy(frame.off_cr);
    cairo_surface_flush(frame.off_surface);
    cr = frame.parent_cr;

    const double scale_px = static_cast<double>(xform.scale) * std::max(dev_sx, dev_sy);
    unsigned char* src_data = cairo_image_surface_get_data(frame.off_surface);
    const int src_stride = cairo_image_surface_get_stride(frame.off_surface);

    if (frame.spec.has_morphology()) {
      svg::filter::morph_argb32(src_data, frame.width_px, frame.height_px, src_stride, frame.spec.morph_op,
                                svg::filter::clamp_morph_px(frame.spec.morph_rx, static_cast<double>(xform.scale) * dev_sx),
                                svg::filter::clamp_morph_px(frame.spec.morph_ry, static_cast<double>(xform.scale) * dev_sy));
      cairo_surface_mark_dirty(frame.off_surface);
    }
    if (frame.spec.has_blur()) {
      svg::filter::blur_argb32(src_data, frame.width_px, frame.height_px, src_stride,
                               svg::filter::clamp_sigma_px(frame.spec.blur_sigma, scale_px));
      cairo_surface_mark_dirty(frame.off_surface);
    }

    cairo_surface_t* final_surf = frame.off_surface;
    cairo_surface_t* shadow_surf = nullptr;
    if (frame.spec.has_shadow()) {
      shadow_surf = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, frame.width_px, frame.height_px);
      if (shadow_surf != nullptr && cairo_surface_status(shadow_surf) == CAIRO_STATUS_SUCCESS) {
        const double max_shift = static_cast<double>(svg::filter::kMaxLayerDim) * 2.0;
        const double raw_dx = static_cast<double>(frame.spec.shadow_dx) *
                              static_cast<double>(xform.mirror ? -xform.scale : xform.scale) * dev_sx;
        const double raw_dy = static_cast<double>(frame.spec.shadow_dy) * static_cast<double>(xform.scale) * dev_sy;
        const float dx_px = std::isfinite(raw_dx) ? static_cast<float>(std::clamp(raw_dx, -max_shift, max_shift)) : 0.0f;
        const float dy_px = std::isfinite(raw_dy) ? static_cast<float>(std::clamp(raw_dy, -max_shift, max_shift)) : 0.0f;
        const float spread_px =
            std::copysign(svg::filter::clamp_morph_px(std::fabs(frame.spec.shadow_spread), scale_px), frame.spec.shadow_spread);
        svg::filter::drop_shadow_argb32(src_data, src_stride, cairo_image_surface_get_data(shadow_surf),
                                        cairo_image_surface_get_stride(shadow_surf), frame.width_px, frame.height_px,
                                        dx_px, dy_px, svg::filter::clamp_sigma_px(frame.spec.shadow_sigma, scale_px),
                                        frame.spec.shadow_color, spread_px);
        cairo_surface_mark_dirty(shadow_surf);
        cairo_t* comp_cr = cairo_create(shadow_surf);
        cairo_set_source_surface(comp_cr, frame.off_surface, 0.0, 0.0);
        cairo_paint(comp_cr);
        cairo_destroy(comp_cr);
        final_surf = shadow_surf;
      }
    }

    cairo_save(cr);
    cairo_scale(cr, xform.mirror ? (-1.0 / xform.scale) : (1.0 / xform.scale), 1.0 / xform.scale);
    cairo_translate(cr, -xform.tx, -xform.ty);
    cairo_scale(cr, 1.0 / dev_sx, 1.0 / dev_sy);
    cairo_set_source_surface(cr, final_surf, static_cast<double>(-frame.pad_px_x),
                             static_cast<double>(-frame.pad_px_y));
    cairo_paint_with_alpha(cr, std::clamp(static_cast<double>(frame.spec.opacity), 0.0, 1.0));
    cairo_restore(cr);

    if (shadow_surf != nullptr) cairo_surface_destroy(shadow_surf);
    cairo_surface_destroy(frame.off_surface);
  }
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
  CairoPathBackend backend{cr, std::max(0.0, width), std::max(0.0, height), {}, 1.0, 1.0, {}};
  const bool drawn = svg::draw_picture(bytes, static_cast<float>(width), static_cast<float>(height), tint, backend,
                                       mirror_horizontal);
  cairo_restore(cr);
  return drawn;
}

std::unique_ptr<nv::gtk::GtkPaintComponent> make_svg_paint_component() {
  return std::make_unique<GtkSvgPaintComponent>();
}

}  // namespace nv::svg_gtk
