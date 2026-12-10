// `nv.shader` Qt 6 `PaintComponent`: cached `QImage::Format_RGBA8888_Premultiplied` surfaces
// evaluated via `nv::shader_cxx` and painted with `QPainter::drawImage` + rounded/squircle clip.
#include <nv/shader/qt/paint_component.hpp>

#include <nv/host/clock.hpp>
#include <nv/host/core_resources.hpp>

#include <QPaintDevice>
#include <QPainter>
#include <QPainterPath>
#include <QRectF>

#include <algorithm>
#include <cmath>

namespace nv::shader_qt {

namespace {

struct PainterSaveGuard {
  QPainter& painter;
  explicit PainterSaveGuard(QPainter& p) : painter(p) { painter.save(); }
  ~PainterSaveGuard() { painter.restore(); }
  PainterSaveGuard(const PainterSaveGuard&) = delete;
  PainterSaveGuard& operator=(const PainterSaveGuard&) = delete;
};

[[nodiscard]] QPainterPath build_clip_path(const QRectF& bounds, float radius, uint8_t corner_curve) {
  QPainterPath path;
  if (radius <= 0.0f) {
    path.addRect(bounds);
    return path;
  }
  if (corner_curve == NV_CORNER_CURVE_CONTINUOUS) {
    host::emit_continuous_rrect(
        static_cast<float>(bounds.x()), static_cast<float>(bounds.y()), static_cast<float>(bounds.width()),
        static_cast<float>(bounds.height()), radius,
        [&path](float x, float y) { path.moveTo(static_cast<qreal>(x), static_cast<qreal>(y)); },
        [&path](float x, float y) { path.lineTo(static_cast<qreal>(x), static_cast<qreal>(y)); },
        [&path](float c1x, float c1y, float c2x, float c2y, float x, float y) {
          path.cubicTo(static_cast<qreal>(c1x), static_cast<qreal>(c1y), static_cast<qreal>(c2x),
                       static_cast<qreal>(c2y), static_cast<qreal>(x), static_cast<qreal>(y));
        },
        [&path]() { path.closeSubpath(); });
    return path;
  }
  const qreal r = static_cast<qreal>(radius);
  path.addRoundedRect(bounds, r, r);
  return path;
}

}  // namespace

QtShaderPaintComponent::QtShaderPaintComponent(size_t max_entries, size_t max_bytes) noexcept
    : cache_(max_entries, max_bytes) {}

void QtShaderPaintComponent::prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables,
                                           const host::TableReader& table, std::span<const uint32_t> dirty_owners,
                                           std::span<const uint32_t> detached_owners,
                                           std::span<const uint32_t> resource_dirty_owners,
                                           host::ResourceBinder& binder, host::ResourceLookup resources,
                                           host::PaintInvalidator invalidator, bool full) {
  state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                       invalidator, full);
}

QImage QtShaderPaintComponent::rasterize_image(const shader_cxx::ShaderPaintState::Entry& entry, uint32_t w, uint32_t h,
                                               float time_s, float scale) {
  const shader_cxx::ShaderUniformsView* uniforms = entry.uniforms_view ? &*entry.uniforms_view : nullptr;

  if (entry.row.preset == shader_cxx::ShaderPreset::Custom && entry.source_view.has_value()) {
    if (spirv_hook_ && entry.source_view->spirv_word_count() > 0u) {
      if (const auto hdr = shader_cxx::inspect_spirv_header(*entry.source_view); hdr.has_value()) {
        spirv_scratch_.resize(entry.source_view->spirv_word_count());
        if (entry.source_view->copy_spirv_words(spirv_scratch_) == spirv_scratch_.size()) {
          QImage spv_img = spirv_hook_(spirv_scratch_, *hdr, w, h, time_s, scale, uniforms);
          if (!spv_img.isNull()) return spv_img;
        }
      }
    }
#if defined(QT_OPENGL_LIB)
    if (const auto glsl = entry.source_view->glsl_es300(); glsl.has_value()) {
      QImage gl_img = gl_renderer_.render_image(entry.source_hash, *glsl, w, h, time_s, scale, uniforms);
      if (!gl_img.isNull()) return gl_img;
    }
#endif
  }

  QImage img(static_cast<int>(w), static_cast<int>(h), QImage::Format_RGBA8888_Premultiplied);
  if (img.isNull() || img.bits() == nullptr || img.bytesPerLine() <= 0) return {};
  const bool ok = shader_cxx::render_preset_rgba_strided(entry.row.preset, w, h, time_s, uniforms, img.bits(),
                                                         static_cast<size_t>(img.bytesPerLine()));
  return ok ? img : QImage();
}

bool QtShaderPaintComponent::paint(nv::qt::QtPaintContext& ctx, uint32_t node_id, const NvLayoutRect& content_rect) {
  if (ctx.painter == nullptr) return false;
  if (!std::isfinite(content_rect.width) || !std::isfinite(content_rect.height) || content_rect.width <= 0.0f ||
      content_rect.height <= 0.0f) {
    return false;
  }
  const shader_cxx::ShaderPaintState::Entry* entry = state_.find(node_id);
  if (entry == nullptr) return false;

  float dpr = 1.0f;
  if (const QPaintDevice* dev = ctx.painter->device(); dev != nullptr) {
    const qreal raw = dev->devicePixelRatioF();
    if (std::isfinite(raw) && raw > 0.0) dpr = static_cast<float>(raw);
  }
  const auto [rw, rh] = shader_cxx::resolve_raster_dimensions(content_rect.width, content_rect.height, dpr);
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
      shader_cxx::quantize_scale(dpr),
  };

  QImage transient;
  const QImage* image = cache_.find(key);
  if (image == nullptr) {
    QImage rendered = rasterize_image(*entry, rw, rh, shader_cxx::dequantize_time_s(qtime), dpr);
    if (rendered.isNull()) return false;
    const size_t byte_cost = static_cast<size_t>(std::max<qsizetype>(1, rendered.sizeInBytes()));
    if (byte_cost <= cache_.max_bytes()) {
      image = cache_.insert(key, std::move(rendered), byte_cost);
      if (image == nullptr) return false;
    } else {
      transient = std::move(rendered);
      image = &transient;
    }
  }

  PainterSaveGuard guard(*ctx.painter);
  const QRectF dst(static_cast<qreal>(content_rect.x), static_cast<qreal>(content_rect.y),
                   static_cast<qreal>(content_rect.width), static_cast<qreal>(content_rect.height));
  ctx.painter->setRenderHint(QPainter::Antialiasing, true);
  ctx.painter->setRenderHint(QPainter::SmoothPixmapTransform, true);
  if (entry->row.flags.clip_to_bounds()) {
    const float radius = entry->clamped_radius(content_rect.width, content_rect.height);
    if (radius > 0.0f) {
      ctx.painter->setClipPath(build_clip_path(dst, radius, entry->corner_curve), Qt::IntersectClip);
    } else {
      ctx.painter->setClipRect(dst, Qt::IntersectClip);
    }
  }
  ctx.painter->drawImage(dst, *image);
  return true;
}

void QtShaderPaintComponent::clear() noexcept {
  state_.clear();
  cache_.clear();
  spirv_scratch_.clear();
  spirv_scratch_.shrink_to_fit();
#if defined(QT_OPENGL_LIB)
  gl_renderer_.reset();
#endif
}

void QtShaderPaintComponent::prune_resources() noexcept {
  cache_.clear();
  spirv_scratch_.clear();
  spirv_scratch_.shrink_to_fit();
#if defined(QT_OPENGL_LIB)
  gl_renderer_.trim_programs();
  gl_renderer_.release_offscreen();
#endif
}

void QtShaderPaintComponent::trim_memory(NvMemoryPressureLevel level) noexcept {
  cache_.trim_memory(level);
  if (level >= NV_MEMORY_PRESSURE_CRITICAL) {
    spirv_scratch_.clear();
    spirv_scratch_.shrink_to_fit();
  }
#if defined(QT_OPENGL_LIB)
  if (level >= NV_MEMORY_PRESSURE_BACKGROUND) {
    gl_renderer_.trim_programs();
  }
  if (level >= NV_MEMORY_PRESSURE_CRITICAL) {
    gl_renderer_.release_offscreen();
  }
#endif
}

void QtShaderPaintComponent::on_memory_pressure(NvMemoryPressureLevel level) noexcept { trim_memory(level); }

std::unique_ptr<nv::qt::QtPaintComponent> make_shader_paint_component() {
  return std::make_unique<QtShaderPaintComponent>();
}

}  // namespace nv::shader_qt
