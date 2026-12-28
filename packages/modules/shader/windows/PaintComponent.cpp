// `nv.shader` Windows Direct2D `PaintComponent`: cached `ID2D1Bitmap` (`DXGI_FORMAT_B8G8R8A8_UNORM`,
// `D2D1_ALPHA_MODE_PREMULTIPLIED`) evaluated via `nv::shader_cxx` with rounded / squircle clip-to-bounds
// and COM-referenced render-target / device-lost cleanup.
#include <nv/shader/windows/paint_component.hpp>
#include <nv/shader/windows/renderer.hpp>

#include <nv/host/clock.hpp>
#include <nv/host/core_resources.hpp>

#include <algorithm>
#include <cmath>

namespace nv::shader_windows {

#if defined(_WIN32)
namespace {

[[nodiscard]] ID2D1Geometry* build_clip_geometry(ID2D1Factory* factory, const D2D1_RECT_F& bounds, float radius,
                                                 uint8_t corner_curve) noexcept {
  if (factory == nullptr || radius <= 0.0f) return nullptr;
  if (corner_curve == NV_CORNER_CURVE_CONTINUOUS) {
    ID2D1PathGeometry* path = nullptr;
    ID2D1GeometrySink* sink = nullptr;
    if (SUCCEEDED(factory->CreatePathGeometry(&path)) && path != nullptr && SUCCEEDED(path->Open(&sink)) &&
        sink != nullptr) {
      host::emit_continuous_rrect(
          bounds.left, bounds.top, bounds.right - bounds.left, bounds.bottom - bounds.top, radius,
          [sink](float x, float y) { sink->BeginFigure(D2D1::Point2F(x, y), D2D1_FIGURE_BEGIN_FILLED); },
          [sink](float x, float y) { sink->AddLine(D2D1::Point2F(x, y)); },
          [sink](float c1x, float c1y, float c2x, float c2y, float x, float y) {
            sink->AddBezier(D2D1::BezierSegment(D2D1::Point2F(c1x, c1y), D2D1::Point2F(c2x, c2y),
                                                D2D1::Point2F(x, y)));
          },
          [sink]() { sink->EndFigure(D2D1_FIGURE_END_CLOSED); });
      const HRESULT hr = sink->Close();
      sink->Release();
      if (SUCCEEDED(hr)) return path;
      path->Release();
    } else {
      if (sink != nullptr) sink->Release();
      if (path != nullptr) path->Release();
    }
  }
  ID2D1RoundedRectangleGeometry* rrect = nullptr;
  const D2D1_ROUNDED_RECT rr = D2D1::RoundedRect(bounds, radius, radius);
  if (FAILED(factory->CreateRoundedRectangleGeometry(&rr, &rrect))) return nullptr;
  return rrect;
}

}  // namespace
#endif

WinShaderPaintComponent::WinShaderPaintComponent(size_t max_entries, size_t max_bytes) noexcept
#if defined(_WIN32)
    : cache_(max_entries, max_bytes)
#endif
{
#if !defined(_WIN32)
  (void)max_entries;
  (void)max_bytes;
#endif
}

WinShaderPaintComponent::~WinShaderPaintComponent() noexcept { clear(); }

void WinShaderPaintComponent::prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables,
                                            const host::TableReader& table, std::span<const uint32_t> dirty_owners,
                                            std::span<const uint32_t> detached_owners,
                                            std::span<const uint32_t> resource_dirty_owners,
                                            host::ResourceBinder& binder, host::ResourceLookup resources,
                                            host::PaintInvalidator invalidator, bool full) {
  state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                       invalidator, full);
}

#if defined(_WIN32)
void WinShaderPaintComponent::release_target() noexcept {
  cache_.clear();
  if (target_ != nullptr) {
    target_->Release();
    target_ = nullptr;
  }
}

void WinShaderPaintComponent::bind_target(ID2D1RenderTarget* rt) noexcept {
  if (rt == target_) return;
  release_target();
  target_ = rt;
  if (target_ != nullptr) {
    target_->AddRef();
  }
}

ID2D1Bitmap* WinShaderPaintComponent::rasterize_bitmap(ID2D1RenderTarget* rt,
                                                       const shader_cxx::ShaderPaintState::Entry& entry, uint32_t w,
                                                       uint32_t h, float time_s, float scale) {
  if (rt == nullptr || w == 0u || h == 0u) return nullptr;
  const size_t pitch = static_cast<size_t>(w) * 4u;
  const size_t byte_len = pitch * static_cast<size_t>(h);
  const shader_cxx::ShaderUniformOverlay uniforms = entry.effective_uniforms();

  bool rendered_gpu = false;
  if (entry.row.preset == shader_cxx::ShaderPreset::Custom && entry.source_view.has_value()) {
    if (const auto hlsl = entry.source_view->hlsl(); hlsl.has_value()) {
      rendered_gpu = hlsl_renderer_.render_bgra_premultiplied(entry.source_hash, *hlsl, w, h, time_s, scale, uniforms,
                                                              scratch_bgra_);
    }
  }

  if (!rendered_gpu) {
    scratch_bgra_.resize(byte_len);
    // Little-endian ARGB32 words (`(a<<24)|(r<<16)|(g<<8)|b`) lay out in memory as premultiplied
    // BGRA8, matching `DXGI_FORMAT_B8G8R8A8_UNORM` supported by all Direct2D targets including DC/WARP.
    if (!shader_cxx::render_preset_argb32_strided(entry.row.preset, w, h, time_s, uniforms, scratch_bgra_.data(),
                                                  pitch)) {
      return nullptr;
    }
  }

  ID2D1Bitmap* bmp = nullptr;
  const D2D1_BITMAP_PROPERTIES props = D2D1::BitmapProperties(
      D2D1::PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_PREMULTIPLIED));
  const HRESULT hr = rt->CreateBitmap(D2D1::SizeU(w, h), scratch_bgra_.data(), static_cast<UINT32>(pitch), &props,
                                      &bmp);
  if (FAILED(hr) || bmp == nullptr) {
    if (bmp != nullptr) bmp->Release();
    return nullptr;
  }
  return bmp;
}
#endif

bool WinShaderPaintComponent::paint(nv::win::WinPaintContext& ctx, uint32_t node_id, const NvLayoutRect& content_rect) {
#if defined(_WIN32)
  if (ctx.rt == nullptr) return false;
  if (!std::isfinite(content_rect.width) || !std::isfinite(content_rect.height) || content_rect.width <= 0.0f ||
      content_rect.height <= 0.0f) {
    return false;
  }
  const shader_cxx::ShaderPaintState::Entry* entry = state_.find(node_id);
  if (entry == nullptr) return false;

  bind_target(ctx.resource_target());

  FLOAT dpi_x = 96.0f;
  FLOAT dpi_y = 96.0f;
  ctx.rt->GetDpi(&dpi_x, &dpi_y);
  const float scale = std::max(dpi_x, dpi_y) / 96.0f;
  const auto [rw, rh] = shader_cxx::resolve_raster_dimensions(content_rect.width, content_rect.height, scale);
  if (rw == 0u || rh == 0u) return false;

  const float raw_time_s = entry->resolved_time_s(host::steady_now_ms());
  const int64_t qtime = shader_cxx::quantize_time_s(raw_time_s);
  const shader_cxx::ShaderSurfaceKey key{static_cast<uint8_t>(entry->row.preset),
                                         entry->effective_uniforms_hash, qtime, rw, rh,
                                         entry->source_hash, shader_cxx::quantize_scale(scale)};

  ID2D1Bitmap* bmp = nullptr;
  ID2D1Bitmap* owned_transient = nullptr;
  if (ID2D1Bitmap** hit = cache_.find(key); hit != nullptr) {
    bmp = *hit;
  } else {
    ID2D1Bitmap* created = rasterize_bitmap(ctx.resource_target(), *entry, rw, rh, shader_cxx::dequantize_time_s(qtime), scale);
    if (created == nullptr) return false;
    const size_t byte_cost = static_cast<size_t>(rw) * static_cast<size_t>(rh) * 4u;
    if (byte_cost <= cache_.max_bytes()) {
      if (ID2D1Bitmap** inserted = cache_.insert(key, created, byte_cost); inserted != nullptr) {
        bmp = *inserted;
      } else {
        return false;
      }
    } else {
      bmp = created;
      owned_transient = created;
    }
  }

  const D2D1_RECT_F dst = D2D1::RectF(content_rect.x, content_rect.y, content_rect.x + content_rect.width,
                                      content_rect.y + content_rect.height);

  if (entry->row.flags.clip_to_bounds()) {
    const float radius = entry->clamped_radius(content_rect.width, content_rect.height);
    if (radius > 0.0f && ctx.factory != nullptr) {
      ID2D1Geometry* mask = build_clip_geometry(ctx.factory, dst, radius, entry->corner_curve);
      ID2D1Layer* layer = nullptr;
      if (mask != nullptr && SUCCEEDED(ctx.rt->CreateLayer(&layer)) && layer != nullptr) {
        const D2D1_LAYER_PARAMETERS params =
            D2D1::LayerParameters(dst, mask, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1::IdentityMatrix(), 1.0f, nullptr,
                                  D2D1_LAYER_OPTIONS_NONE);
        ctx.rt->PushLayer(&params, layer);
        ctx.rt->DrawBitmap(bmp, dst, 1.0f, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR);
        ctx.rt->PopLayer();
        layer->Release();
        mask->Release();
      } else {
        if (layer != nullptr) layer->Release();
        if (mask != nullptr) mask->Release();
        ctx.rt->PushAxisAlignedClip(dst, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        ctx.rt->DrawBitmap(bmp, dst, 1.0f, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR);
        ctx.rt->PopAxisAlignedClip();
      }
    } else {
      ctx.rt->PushAxisAlignedClip(dst, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
      ctx.rt->DrawBitmap(bmp, dst, 1.0f, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR);
      ctx.rt->PopAxisAlignedClip();
    }
  } else {
    ctx.rt->DrawBitmap(bmp, dst, 1.0f, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR);
  }

  if (owned_transient != nullptr) owned_transient->Release();
  return true;
#else
  (void)ctx;
  (void)node_id;
  (void)content_rect;
  return false;
#endif
}

void WinShaderPaintComponent::clear() noexcept {
  state_.clear();
#if defined(_WIN32)
  release_target();
  hlsl_renderer_.reset();
  scratch_bgra_.clear();
  scratch_bgra_.shrink_to_fit();
#endif
}

void WinShaderPaintComponent::prune_resources() noexcept {
#if defined(_WIN32)
  release_target();
  hlsl_renderer_.trim_programs();
  hlsl_renderer_.release_offscreen();
  scratch_bgra_.clear();
  scratch_bgra_.shrink_to_fit();
#endif
}

void WinShaderPaintComponent::trim_memory(NvMemoryPressureLevel level) noexcept {
#if defined(_WIN32)
  cache_.trim_memory(level);
  if (level >= NV_MEMORY_PRESSURE_BACKGROUND) {
    hlsl_renderer_.trim_programs();
    scratch_bgra_.clear();
    scratch_bgra_.shrink_to_fit();
  }
  if (level >= NV_MEMORY_PRESSURE_CRITICAL) {
    hlsl_renderer_.release_offscreen();
  }
#else
  (void)level;
#endif
}

void WinShaderPaintComponent::on_memory_pressure(NvMemoryPressureLevel level) noexcept { trim_memory(level); }

std::unique_ptr<nv::win::WinPaintComponent> make_shader_paint_component() {
  return std::make_unique<WinShaderPaintComponent>();
}

#if defined(_WIN32)
bool ShaderRenderer::paint(ID2D1RenderTarget* rt, const shader_cxx::ShaderProps& props, float x, float y, float width,
                           float height, float scale) {
  if (rt == nullptr || !std::isfinite(width) || !std::isfinite(height) || width <= 0.0f || height <= 0.0f) {
    return false;
  }
  const auto [rw, rh] = shader_cxx::resolve_raster_dimensions(width, height, scale);
  if (rw == 0u || rh == 0u) return false;
  const size_t pitch = static_cast<size_t>(rw) * 4u;
  const size_t byte_len = pitch * static_cast<size_t>(rh);
  const auto uniforms = props.decoded_uniforms();
  const auto source = props.decoded_source();

  bool rendered_gpu = false;
  if (props.preset == shader_cxx::ShaderPreset::Custom && source.has_value()) {
    if (const auto hlsl = source->hlsl(); hlsl.has_value()) {
      rendered_gpu = hlsl_renderer_.render_bgra_premultiplied(source->content_hash(), *hlsl, rw, rh, props.time_s,
                                                              scale, uniforms ? &*uniforms : nullptr, scratch_bgra_);
    }
  }
  if (!rendered_gpu) {
    scratch_bgra_.resize(byte_len);
    if (!shader_cxx::render_shader_argb32(props, rw, rh, scratch_bgra_.data(), pitch)) return false;
  }
  ID2D1Bitmap* bmp = nullptr;
  const D2D1_BITMAP_PROPERTIES bmp_props = D2D1::BitmapProperties(
      D2D1::PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_PREMULTIPLIED));
  if (FAILED(rt->CreateBitmap(D2D1::SizeU(rw, rh), scratch_bgra_.data(), static_cast<UINT32>(pitch), &bmp_props,
                              &bmp)) ||
      bmp == nullptr) {
    if (bmp != nullptr) bmp->Release();
    return false;
  }
  const D2D1_RECT_F dst = D2D1::RectF(x, y, x + width, y + height);
  rt->DrawBitmap(bmp, &dst, 1.0f, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR);
  bmp->Release();
  return true;
}
#else
bool ShaderRenderer::paint(const shader_cxx::ShaderProps& props, float, float, float width, float height, float scale) {
  const auto [rw, rh] = shader_cxx::resolve_raster_dimensions(width, height, scale);
  if (rw == 0u || rh == 0u) return false;
  std::vector<uint8_t> rgba(static_cast<size_t>(rw) * static_cast<size_t>(rh) * 4u, 0u);
  return shader_cxx::render_shader_rgba(props, rw, rh, rgba);
}
#endif

}  // namespace nv::shader_windows
