// `nv.canvas` on GTK4: flat `nv.res.draw_list` replayed onto Cairo as a `GtkPaintComponent`.
#include <nv/canvas/gtk/paint_component.hpp>
#include <nv/canvas/paint_state.hpp>

#include <algorithm>
#include <cmath>

namespace nv::canvas_gtk {

using namespace nv::canvas;

namespace {

class GtkCanvasPaintComponent final : public nv::gtk::GtkPaintComponent {
 public:
  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_CANVAS_DESC.key; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables&, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full) override {
    state_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                         invalidator, full);
  }

  bool paint(nv::gtk::GtkPaintContext& ctx, uint32_t node_id, const NvLayoutRect& content_rect) override {
    const std::span<const uint8_t> bytes = state_.bytes_for(node_id);
    if (bytes.empty()) return false;
    return render_draw_list_to_cairo(ctx.cr, static_cast<double>(content_rect.width),
                                     static_cast<double>(content_rect.height), bytes)
        .ok();
  }

  void clear() noexcept override { state_.clear(); }

 private:
  CanvasPaintState state_;
};

}  // namespace

DrawListDecodeResult render_draw_list_to_cairo(cairo_t* cr, double width, double height,
                                               std::span<const uint8_t> bytes) noexcept {
  if (cr == nullptr || bytes.empty()) {
    return DrawListDecodeResult{DrawListError::Ok, 0u, 0u};
  }
  const DrawListDecodeResult check = validate_draw_list(bytes);
  if (!check.ok()) {
    return check;
  }

  const double bw = std::max(0.0, std::isfinite(width) ? width : 0.0);
  const double bh = std::max(0.0, std::isfinite(height) ? height : 0.0);
  if (bw <= 0.0 || bh <= 0.0) {
    return DrawListDecodeResult{DrawListError::Ok, 0u, bytes.size()};
  }

  cairo_save(cr);
  cairo_set_antialias(cr, CAIRO_ANTIALIAS_DEFAULT);
  cairo_rectangle(cr, 0.0, 0.0, bw, bh);
  cairo_clip(cr);

  struct CairoDrawVisitor {
    cairo_t* ctx;
    double w;
    double h;

    static void set_color(cairo_t* c, DrawColorRgba col) noexcept {
      cairo_set_source_rgba(c, static_cast<double>(col.r) / 255.0, static_cast<double>(col.g) / 255.0,
                            static_cast<double>(col.b) / 255.0, static_cast<double>(col.a) / 255.0);
    }

    void on_clear(const DrawClearOp& op) noexcept {
      cairo_save(ctx);
      cairo_set_operator(ctx, CAIRO_OPERATOR_SOURCE);
      set_color(ctx, op.color);
      cairo_rectangle(ctx, 0.0, 0.0, w, h);
      cairo_fill(ctx);
      cairo_restore(ctx);
    }

    void on_fill_rect(const DrawFillRectOp& op) noexcept {
      if (op.w <= 0.0f || op.h <= 0.0f || op.color.a == 0u) return;
      set_color(ctx, op.color);
      cairo_rectangle(ctx, static_cast<double>(op.x), static_cast<double>(op.y), static_cast<double>(op.w),
                      static_cast<double>(op.h));
      cairo_fill(ctx);
    }

    void on_fill_rounded_rect(const DrawFillRoundedRectOp& op) noexcept {
      if (op.w <= 0.0f || op.h <= 0.0f || op.color.a == 0u) return;
      const double rx = static_cast<double>(op.x);
      const double ry = static_cast<double>(op.y);
      const double rw = static_cast<double>(op.w);
      const double rh = static_cast<double>(op.h);
      const double r = std::clamp(static_cast<double>(op.radius), 0.0, std::min(rw, rh) * 0.5);
      set_color(ctx, op.color);
      if (r <= 0.0) {
        cairo_rectangle(ctx, rx, ry, rw, rh);
        cairo_fill(ctx);
        return;
      }
      constexpr double kHalfPi = 1.57079632679489661923;
      constexpr double kPi = 3.14159265358979323846;
      cairo_new_sub_path(ctx);
      cairo_arc(ctx, rx + rw - r, ry + r, r, -kHalfPi, 0.0);
      cairo_arc(ctx, rx + rw - r, ry + rh - r, r, 0.0, kHalfPi);
      cairo_arc(ctx, rx + r, ry + rh - r, r, kHalfPi, kPi);
      cairo_arc(ctx, rx + r, ry + r, r, kPi, kPi + kHalfPi);
      cairo_close_path(ctx);
      cairo_fill(ctx);
    }

    void on_fill_circle(const DrawFillCircleOp& op) noexcept {
      if (op.radius <= 0.0f || op.color.a == 0u) return;
      constexpr double kTwoPi = 6.28318530717958647692;
      set_color(ctx, op.color);
      cairo_new_sub_path(ctx);
      cairo_arc(ctx, static_cast<double>(op.cx), static_cast<double>(op.cy), static_cast<double>(op.radius), 0.0,
                kTwoPi);
      cairo_close_path(ctx);
      cairo_fill(ctx);
    }

    void on_stroke_line(const DrawStrokeLineOp& op) noexcept {
      if (op.width <= 0.0f || op.color.a == 0u) return;
      set_color(ctx, op.color);
      cairo_set_line_width(ctx, static_cast<double>(op.width));
      cairo_set_line_cap(ctx, CAIRO_LINE_CAP_ROUND);
      cairo_set_line_join(ctx, CAIRO_LINE_JOIN_ROUND);
      cairo_new_path(ctx);
      cairo_move_to(ctx, static_cast<double>(op.x0), static_cast<double>(op.y0));
      cairo_line_to(ctx, static_cast<double>(op.x1), static_cast<double>(op.y1));
      cairo_stroke(ctx);
    }

    void on_stroke_polyline(const DrawStrokePolylineOp& op) noexcept {
      if (op.points.empty() || op.width <= 0.0f || op.color.a == 0u) return;
      if (op.points.size() == 1u) {
        constexpr double kTwoPi = 6.28318530717958647692;
        const double r = std::max(static_cast<double>(op.width) * 0.5, 0.5);
        set_color(ctx, op.color);
        cairo_new_sub_path(ctx);
        cairo_arc(ctx, static_cast<double>(op.points[0u].x), static_cast<double>(op.points[0u].y), r, 0.0, kTwoPi);
        cairo_close_path(ctx);
        cairo_fill(ctx);
        return;
      }
      set_color(ctx, op.color);
      cairo_set_line_width(ctx, static_cast<double>(op.width));
      cairo_set_line_cap(ctx, CAIRO_LINE_CAP_ROUND);
      cairo_set_line_join(ctx, CAIRO_LINE_JOIN_ROUND);
      cairo_new_path(ctx);
      const DrawPoint p0 = op.points[0u];
      cairo_move_to(ctx, static_cast<double>(p0.x), static_cast<double>(p0.y));
      for (size_t i = 1u; i < op.points.size(); ++i) {
        const DrawPoint pt = op.points[i];
        cairo_line_to(ctx, static_cast<double>(pt.x), static_cast<double>(pt.y));
      }
      cairo_stroke(ctx);
    }

    void on_clip_rect(const DrawClipRectOp& op) noexcept {
      cairo_save(ctx);
      const double cw = (op.w > 0.0f) ? static_cast<double>(op.w) : 0.0;
      const double ch = (op.h > 0.0f) ? static_cast<double>(op.h) : 0.0;
      cairo_rectangle(ctx, static_cast<double>(op.x), static_cast<double>(op.y), cw, ch);
      cairo_clip(ctx);
    }

    void on_restore_clip(const DrawRestoreClipOp&) noexcept { cairo_restore(ctx); }
  };

  CairoDrawVisitor visitor{cr, bw, bh};
  (void)stream_validated_draw_list(bytes, visitor);
  cairo_restore(cr);
  return check;
}

std::unique_ptr<nv::gtk::GtkPaintComponent> make_canvas_paint_component() {
  return std::make_unique<GtkCanvasPaintComponent>();
}

}  // namespace nv::canvas_gtk
