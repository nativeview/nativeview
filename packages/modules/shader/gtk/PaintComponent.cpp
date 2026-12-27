// `nv.shader` GTK4 `PaintComponent`: cached `CAIRO_FORMAT_ARGB32` (premultiplied BGRA on LE)
// surfaces evaluated via `nv::shader_cxx` with rounded / G2 continuous squircle clipping.
#include <nv/shader/gtk/gl_renderer.hpp>
#include <nv/shader/gtk/paint_component.hpp>
#include <nv/shader/gtk/shader_widget.hpp>

#include <nv/host/clock.hpp>
#include <nv/host/core_resources.hpp>
#include <nv/paint_helpers.hpp>

#include <algorithm>
#include <cmath>

namespace nv::shader_gtk {

namespace {

struct CairoSaveGuard {
  cairo_t* cr = nullptr;
  explicit CairoSaveGuard(cairo_t* c) noexcept : cr(c) { cairo_save(cr); }
  ~CairoSaveGuard() noexcept { cairo_restore(cr); }
  CairoSaveGuard(const CairoSaveGuard&) = delete;
  CairoSaveGuard& operator=(const CairoSaveGuard&) = delete;
};

void clip_shader_bounds(cairo_t* cr, double w, double h, float radius, uint8_t corner_curve) noexcept {
  cairo_new_path(cr);
  if (radius > 0.0f) {
    if (corner_curve == NV_CORNER_CURVE_CONTINUOUS) {
      host::emit_continuous_rrect(
          0.0f, 0.0f, static_cast<float>(w), static_cast<float>(h), radius,
          [cr](float x, float y) { cairo_move_to(cr, static_cast<double>(x), static_cast<double>(y)); },
          [cr](float x, float y) { cairo_line_to(cr, static_cast<double>(x), static_cast<double>(y)); },
          [cr](float c1x, float c1y, float c2x, float c2y, float x, float y) {
            cairo_curve_to(cr, static_cast<double>(c1x), static_cast<double>(c1y), static_cast<double>(c2x),
                           static_cast<double>(c2y), static_cast<double>(x), static_cast<double>(y));
          },
          [cr]() { cairo_close_path(cr); });
    } else {
      cairo_new_sub_path(cr);
      host::trace_rounded_rect(0.0, 0.0, w, h, static_cast<double>(radius),
                               [cr](double cx, double cy, double rr, double a0, double a1) {
                                 cairo_arc(cr, cx, cy, rr, a0, a1);
                               });
      cairo_close_path(cr);
    }
  } else {
    cairo_rectangle(cr, 0.0, 0.0, w, h);
  }
  cairo_clip(cr);
}

}  // namespace

GtkShaderPaintComponent::GtkShaderPaintComponent(size_t max_entries, size_t max_bytes) noexcept
    : cache_(max_entries, max_bytes) {}

GtkShaderPaintComponent::~GtkShaderPaintComponent() noexcept { clear(); }

void GtkShaderPaintComponent::prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables,
                                            const host::TableReader& table, std::span<const uint32_t> dirty_owners,
                                            std::span<const uint32_t> detached_owners,
                                            std::span<const uint32_t> resource_dirty_owners,
                                            host::ResourceBinder& binder, host::ResourceLookup resources,
                                            host::PaintInvalidator invalidator, bool full) {
  state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                       invalidator, full);
}

cairo_surface_t* GtkShaderPaintComponent::rasterize_surface(const shader_cxx::ShaderPaintState::Entry& entry,
                                                            uint32_t w, uint32_t h, float time_s,
                                                            float scale) noexcept {
  const shader_cxx::ShaderUniformsView* uniforms = entry.uniforms_view ? &*entry.uniforms_view : nullptr;

  if (entry.row.preset == shader_cxx::ShaderPreset::Custom && entry.source_view.has_value()) {
    if (const auto glsl = entry.source_view->glsl_es300(); glsl.has_value()) {
      if (!gl_renderer_) {
        try {
          gl_renderer_ = std::make_unique<GtkGlShaderRenderer>();
        } catch (...) {
          gl_renderer_.reset();
        }
      }
      if (gl_renderer_) {
        if (cairo_surface_t* gpu_surf =
                gl_renderer_->render_surface(entry.source_hash, *glsl, w, h, time_s, scale, uniforms);
            gpu_surf != nullptr) {
          return gpu_surf;
        }
      }
    }
  }

  cairo_surface_t* surface =
      cairo_image_surface_create(CAIRO_FORMAT_ARGB32, static_cast<int>(w), static_cast<int>(h));
  if (surface == nullptr || cairo_surface_status(surface) != CAIRO_STATUS_SUCCESS) {
    if (surface != nullptr) cairo_surface_destroy(surface);
    return nullptr;
  }
  cairo_surface_flush(surface);
  unsigned char* data = cairo_image_surface_get_data(surface);
  const int stride = cairo_image_surface_get_stride(surface);
  if (data == nullptr || stride <= 0) {
    cairo_surface_destroy(surface);
    return nullptr;
  }
  const bool ok = shader_cxx::render_preset_argb32_strided(entry.row.preset, w, h, time_s, uniforms, data,
                                                           static_cast<size_t>(stride));
  if (!ok) {
    cairo_surface_destroy(surface);
    return nullptr;
  }
  cairo_surface_mark_dirty(surface);
  return surface;
}

bool GtkShaderPaintComponent::paint(nv::gtk::GtkPaintContext& ctx, uint32_t node_id,
                                    const NvLayoutRect& content_rect) {
  if (ctx.cr == nullptr) return false;
  if (!std::isfinite(content_rect.width) || !std::isfinite(content_rect.height) || content_rect.width <= 0.0f ||
      content_rect.height <= 0.0f) {
    return false;
  }
  const shader_cxx::ShaderPaintState::Entry* entry = state_.find(node_id);
  if (entry == nullptr) return false;

  double sx = 1.0;
  double sy = 1.0;
  if (cairo_surface_t* target = cairo_get_target(ctx.cr); target != nullptr) {
    cairo_surface_get_device_scale(target, &sx, &sy);
  }
  const float scale = static_cast<float>(std::max(sx, sy));
  const auto [rw, rh] = shader_cxx::resolve_raster_dimensions(content_rect.width, content_rect.height, scale);
  if (rw == 0u || rh == 0u) return false;

  const float raw_time_s = entry->resolved_time_s(host::steady_now_ms());
  const int64_t qtime = shader_cxx::quantize_time_s(raw_time_s);
  const shader_cxx::ShaderSurfaceKey key{
      static_cast<uint8_t>(entry->row.preset),
      entry->uniforms_hash,
      qtime,
      rw,
      rh,
      entry->source_hash,
      shader_cxx::quantize_scale(scale),
  };

  cairo_surface_t* surface = nullptr;
  cairo_surface_t* owned_transient = nullptr;
  if (cairo_surface_t** hit = cache_.find(key); hit != nullptr) {
    surface = *hit;
  } else {
    cairo_surface_t* rendered = rasterize_surface(*entry, rw, rh, shader_cxx::dequantize_time_s(qtime), scale);
    if (rendered == nullptr) return false;
    const size_t stride = static_cast<size_t>(std::max(0, cairo_image_surface_get_stride(rendered)));
    const size_t byte_cost = stride * static_cast<size_t>(rh);
    if (byte_cost <= cache_.max_bytes()) {
      if (cairo_surface_t** inserted = cache_.insert(key, rendered, byte_cost); inserted != nullptr) {
        surface = *inserted;
      } else {
        return false;
      }
    } else {
      surface = rendered;
      owned_transient = rendered;
    }
  }

  CairoSaveGuard guard(ctx.cr);
  if (content_rect.x != 0.0f || content_rect.y != 0.0f) {
    cairo_translate(ctx.cr, static_cast<double>(content_rect.x), static_cast<double>(content_rect.y));
  }
  const double bw = static_cast<double>(content_rect.width);
  const double bh = static_cast<double>(content_rect.height);
  if (entry->row.flags.clip_to_bounds()) {
    const float radius = entry->clamped_radius(content_rect.width, content_rect.height);
    clip_shader_bounds(ctx.cr, bw, bh, radius, entry->corner_curve);
  }

  cairo_scale(ctx.cr, bw / static_cast<double>(rw), bh / static_cast<double>(rh));
  cairo_set_source_surface(ctx.cr, surface, 0.0, 0.0);
  if (cairo_pattern_t* pat = cairo_get_source(ctx.cr); pat != nullptr) {
    cairo_pattern_set_extend(pat, CAIRO_EXTEND_PAD);
    cairo_pattern_set_filter(pat, CAIRO_FILTER_BILINEAR);
  }
  // Fill only the surface quad so `CAIRO_EXTEND_PAD` serves bilinear edge sampling without
  // smearing outside `content_rect` when `clip_to_bounds` is false.
  cairo_new_path(ctx.cr);
  cairo_rectangle(ctx.cr, 0.0, 0.0, static_cast<double>(rw), static_cast<double>(rh));
  cairo_fill(ctx.cr);

  if (owned_transient != nullptr) {
    cairo_surface_destroy(owned_transient);
  }
  return true;
}

void GtkShaderPaintComponent::clear() noexcept {
  state_.clear();
  cache_.clear();
  if (gl_renderer_) gl_renderer_->reset();
}

void GtkShaderPaintComponent::prune_resources() noexcept {
  cache_.clear();
  if (gl_renderer_) {
    gl_renderer_->trim_programs();
    gl_renderer_->release_offscreen();
  }
}

void GtkShaderPaintComponent::trim_memory(NvMemoryPressureLevel level) noexcept {
  cache_.trim_memory(level);
  if (gl_renderer_) {
    if (level >= NV_MEMORY_PRESSURE_BACKGROUND) {
      gl_renderer_->trim_programs();
    }
    if (level >= NV_MEMORY_PRESSURE_CRITICAL) {
      gl_renderer_->release_offscreen();
    }
  }
}

void GtkShaderPaintComponent::on_memory_pressure(NvMemoryPressureLevel level) noexcept { trim_memory(level); }

std::unique_ptr<nv::gtk::GtkPaintComponent> make_shader_paint_component() {
  return std::make_unique<GtkShaderPaintComponent>();
}

ShaderWidget::ShaderWidget() : area_(gtk_drawing_area_new()) {
  if (area_ != nullptr) {
    g_object_ref_sink(area_);
    settings_ = gtk_widget_get_settings(area_);
    if (settings_ != nullptr) {
      g_object_ref(settings_);
      const auto changed = +[](GObject*, GParamSpec*, gpointer data) {
        auto* self = static_cast<ShaderWidget*>(data);
        self->sync_tick();
        if (self->area_ != nullptr) gtk_widget_queue_draw(self->area_);
      };
      g_signal_connect(settings_, "notify::gtk-enable-animations", G_CALLBACK(changed), this);
    }
    gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(area_), &ShaderWidget::on_draw, this, nullptr);
    destroy_handler_ = g_signal_connect(area_, "destroy", G_CALLBACK(&ShaderWidget::on_destroy), this);
  }
}

ShaderWidget::~ShaderWidget() {
  if (settings_ != nullptr) {
    g_signal_handlers_disconnect_by_data(settings_, this);
    g_object_unref(settings_);
  }
  stop_tick();
  if (area_ != nullptr) {
    if (destroy_handler_ != 0u) {
      g_signal_handler_disconnect(area_, destroy_handler_);
      destroy_handler_ = 0u;
    }
    gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(area_), nullptr, nullptr, nullptr);
    g_object_unref(area_);
    area_ = nullptr;
  }
}

void ShaderWidget::set_props(shader_cxx::ShaderProps props) {
  props_ = std::move(props);
  sync_tick();
  if (area_ != nullptr) gtk_widget_queue_draw(area_);
}

void ShaderWidget::set_time_s(float time_s) {
  props_.time_s = shader_cxx::sanitize_f32(time_s);
  sync_tick();
  if (area_ != nullptr) gtk_widget_queue_draw(area_);
}

void ShaderWidget::sync_tick() noexcept {
  if (area_ == nullptr) return;
  gboolean enabled = TRUE;
  if (settings_ != nullptr) g_object_get(settings_, "gtk-enable-animations", &enabled, nullptr);
  clock_.sync(props_.time_s, props_.animate, props_.is_running(), enabled == FALSE, host::steady_now_ms());
  if (clock_.running()) {
    if (tick_id_ == 0u) {
      tick_id_ = gtk_widget_add_tick_callback(area_, &ShaderWidget::on_tick, this, nullptr);
    }
  } else {
    stop_tick();
  }
}

void ShaderWidget::stop_tick() noexcept {
  if (area_ != nullptr && tick_id_ != 0u) {
    gtk_widget_remove_tick_callback(area_, tick_id_);
  }
  tick_id_ = 0u;
}

void ShaderWidget::on_draw(GtkDrawingArea*, cairo_t* cr, int width, int height, gpointer data) {
  auto* self = static_cast<ShaderWidget*>(data);
  if (self == nullptr || cr == nullptr || width <= 0 || height <= 0) return;
  const uint32_t w = static_cast<uint32_t>(width);
  const uint32_t h = static_cast<uint32_t>(height);
  const float t = self->clock_.time(host::steady_now_ms());
  cairo_surface_t* surf = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, width, height);
  if (surf == nullptr || cairo_surface_status(surf) != CAIRO_STATUS_SUCCESS) {
    if (surf != nullptr) cairo_surface_destroy(surf);
    return;
  }
  cairo_surface_flush(surf);
  unsigned char* pixels = cairo_image_surface_get_data(surf);
  const int stride = cairo_image_surface_get_stride(surf);
  if (pixels != nullptr && stride > 0 &&
      shader_cxx::render_shader_argb32(self->props_, w, h, pixels, static_cast<size_t>(stride), t)) {
    cairo_surface_mark_dirty(surf);
    CairoSaveGuard guard(cr);
    if (self->props_.clip_to_bounds) {
      const float r = self->props_.clamped_radius(static_cast<float>(width), static_cast<float>(height));
      clip_shader_bounds(cr, static_cast<double>(width), static_cast<double>(height), r,
                         self->props_.continuous_corners ? NV_CORNER_CURVE_CONTINUOUS : NV_CORNER_CURVE_CIRCULAR);
    }
    cairo_set_source_surface(cr, surf, 0.0, 0.0);
    cairo_paint(cr);
  }
  cairo_surface_destroy(surf);
}

gboolean ShaderWidget::on_tick(GtkWidget* widget, GdkFrameClock*, gpointer data) {
  auto* self = static_cast<ShaderWidget*>(data);
  if (self == nullptr || !self->clock_.running()) {
    if (self != nullptr) self->tick_id_ = 0u;
    return G_SOURCE_REMOVE;
  }
  gtk_widget_queue_draw(widget);
  return G_SOURCE_CONTINUE;
}

void ShaderWidget::on_destroy(GtkWidget*, gpointer data) {
  auto* self = static_cast<ShaderWidget*>(data);
  if (self == nullptr) return;
  self->tick_id_ = 0u;
  self->destroy_handler_ = 0u;
  self->area_ = nullptr;
}

}  // namespace nv::shader_gtk
