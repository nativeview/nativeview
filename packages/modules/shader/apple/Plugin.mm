#import <nv/shader/apple/plugin.h>

#include "metal.hpp"

#include <nv/host/clock.hpp>
#include <nv/paint_helpers.hpp>
#include <nv/shader/paint_state.hpp>

#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <mutex>
#include <span>

namespace nv::shader::apple {

namespace {

struct CgImageDestroy {
  void operator()(CGImageRef img) const noexcept {
    if (img != nullptr) CGImageRelease(img);
  }
};

struct AppleResourceLookupCtx {
  NvAppleResourceProvider provider = nil;
  NSData *__strong held = nil;
};

std::span<const uint8_t> lookup_nsdata_resource(void *ctx, uint32_t id,
                                                nv::host::Key64 kind) noexcept {
  auto *state = static_cast<AppleResourceLookupCtx *>(ctx);
  if (state == nullptr || state->provider == nil || id == 0u) return {};
  NSData *data = state->provider(id, kind.value);
  state->held = data;
  if (data == nil || data.length == 0u || data.bytes == nullptr) return {};
  return {static_cast<const uint8_t *>(data.bytes), static_cast<size_t>(data.length)};
}

void invalidate_apple_node(void *ctx, uint32_t node_id) noexcept {
  auto *block = static_cast<NvAppleInvalidateNode __strong *>(ctx);
  if (block != nullptr && *block != nil) (*block)(node_id);
}

void clip_cg_bounds(CGContextRef ctx, CGRect bounds, float radius, uint8_t corner_curve) noexcept {
  const float max_r = 0.5f * static_cast<float>(std::min(bounds.size.width, bounds.size.height));
  const float r = std::clamp(radius, 0.0f, max_r);
  if (r > 0.0f && corner_curve == NV_CORNER_CURVE_CONTINUOUS) {
    CGMutablePathRef path = CGPathCreateMutable();
    if (path != nullptr) {
      nv::host::emit_continuous_rrect(
          static_cast<float>(bounds.origin.x), static_cast<float>(bounds.origin.y),
          static_cast<float>(bounds.size.width), static_cast<float>(bounds.size.height), r,
          [path](float x, float y) { CGPathMoveToPoint(path, nullptr, x, y); },
          [path](float x, float y) { CGPathAddLineToPoint(path, nullptr, x, y); },
          [path](float c1x, float c1y, float c2x, float c2y, float x, float y) {
            CGPathAddCurveToPoint(path, nullptr, c1x, c1y, c2x, c2y, x, y);
          },
          [path]() { CGPathCloseSubpath(path); });
      CGContextAddPath(ctx, path);
      CGPathRelease(path);
      CGContextClip(ctx);
      return;
    }
  }
  if (r > 0.0f) {
    CGPathRef path = CGPathCreateWithRoundedRect(bounds, r, r, nullptr);
    if (path != nullptr) {
      CGContextAddPath(ctx, path);
      CGPathRelease(path);
      CGContextClip(ctx);
      return;
    }
  }
  CGContextClipToRect(ctx, bounds);
}

CGImageRef rasterize_cpu_cgimage(const nv::shader_cxx::ShaderPaintState::Entry &entry, uint32_t w,
                                 uint32_t h, float time_s) noexcept {
  const size_t row_bytes = static_cast<size_t>(w) * 4u;
  const size_t total_bytes = row_bytes * static_cast<size_t>(h);
  if (total_bytes == 0u || row_bytes / 4u != w || total_bytes / row_bytes != h) return nullptr;
  NSMutableData *pixels = [NSMutableData dataWithLength:total_bytes];
  if (pixels == nil) return nullptr;
  auto *dst = static_cast<uint8_t *>(pixels.mutableBytes);
  const nv::shader_cxx::ShaderUniformsView *uniforms =
      entry.uniforms_view ? &*entry.uniforms_view : nullptr;
  if (!nv::shader_cxx::render_preset_rgba_strided(entry.row.preset, w, h, time_s, uniforms, dst,
                                                  row_bytes)) {
    return nullptr;
  }
  return make_cgimage_from_rgba(pixels, w, h, row_bytes);
}

class AppleShaderPaintComponent final : public nv::apple::PaintComponent {
 public:
  uint64_t table_key() const noexcept override { return NV_TABLE_SHADER_KEY; }

  void bind(const nv::host::SceneReader &scene) noexcept override { (void)scene; }

  void prepare_batch(const nv::host::SceneReader &scene, const nv::host::SceneTables &tables,
                     const nv::host::TableReader &table, std::span<const uint32_t> dirty_owners,
                     std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners,
                     nv::host::ResourceBinder &binder, NvAppleResourceProvider _Nullable resources,
                     NvAppleInvalidateNode _Nullable invalidate_node, bool full) override {
    AppleResourceLookupCtx lookup_ctx{resources, nil};
    nv::host::ResourceLookup lookup{&lookup_nsdata_resource, &lookup_ctx};
    NvAppleInvalidateNode inv_block = invalidate_node;
    nv::host::PaintInvalidator invalidator{inv_block != nil ? &invalidate_apple_node : nullptr,
                                           &inv_block};
    state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners,
                         resource_dirty_owners, binder, lookup, invalidator, full);
    ticker_.set_invalidate(invalidate_node);
    const auto &animated = state_.animated_nodes();
    for (uint32_t nid : animated) ticker_.set_live(nid, true);
    ticker_.prune_against(animated, state_.has_live_nodes());
  }

  void set_reduced_motion(bool reduced) noexcept override {
    state_.set_reduced_motion(reduced);
    ticker_.sync(state_.has_live_nodes());
  }

  void paint(const nv::apple::PaintContext &paint) const noexcept override {
    if (paint.phase != nv::apple::PaintPhase::BeforeBorders || paint.ctx == nullptr) return;
    if (!std::isfinite(paint.bounds.size.width) || !std::isfinite(paint.bounds.size.height) ||
        paint.bounds.size.width <= 0.0 || paint.bounds.size.height <= 0.0) {
      return;
    }
    const nv::shader_cxx::ShaderPaintState::Entry *entry = state_.find(paint.node_id);
    if (entry == nullptr) return;

    const CGAffineTransform ctm = CGContextGetCTM(paint.ctx);
    const float scale = std::max(static_cast<float>(std::hypot(ctm.a, ctm.b)),
                                 static_cast<float>(std::hypot(ctm.c, ctm.d)));
    const auto [rw, rh] = nv::shader_cxx::resolve_raster_dimensions(
        static_cast<float>(paint.bounds.size.width), static_cast<float>(paint.bounds.size.height),
        scale);
    if (rw == 0u || rh == 0u) return;
    const float effective_scale =
        static_cast<float>(static_cast<double>(rw) / paint.bounds.size.width);

    const float raw_time_s = entry->resolved_time_s(nv::host::steady_now_ms());
    const int64_t qtime = nv::shader_cxx::quantize_time_s(raw_time_s);
    const nv::shader_cxx::ShaderSurfaceKey key{
        static_cast<uint8_t>(entry->row.preset), entry->uniforms_hash, qtime, rw, rh,
        entry->source_hash, nv::shader_cxx::quantize_scale(effective_scale)};

    CGImageRef retained = nullptr;
    {
      std::lock_guard<std::mutex> lock(cache_mu_);
      if (CGImageRef *hit = cache_.find(key); hit != nullptr && *hit != nullptr) {
        retained = CGImageRetain(*hit);
      }
    }
    if (retained == nullptr) {
      const float t_s = nv::shader_cxx::dequantize_time_s(qtime);
      CGImageRef rendered = nullptr;
      if (entry->row.preset == nv::shader_cxx::ShaderPreset::Custom) {
        if (!entry->source_view.has_value()) return;
        const auto msl = entry->source_view->msl();
        if (!msl.has_value() || msl->empty()) return;
        const auto *u = entry->uniforms_view ? &*entry->uniforms_view : nullptr;
        const auto [status, img] = metal_.render_custom(entry->source_hash, *msl, rw, rh, t_s, effective_scale, u);
        if (status != MetalStatus::Rendered || img == nullptr) return;
        rendered = img;
      } else {
        rendered = rasterize_cpu_cgimage(*entry, rw, rh, t_s);
      }
      if (rendered == nullptr) return;
      const size_t byte_cost = static_cast<size_t>(rw) * static_cast<size_t>(rh) * 4u;
      std::lock_guard<std::mutex> lock(cache_mu_);
      if (byte_cost <= cache_.max_bytes()) {
        if (CGImageRef *inserted = cache_.insert(key, rendered, byte_cost);
            inserted != nullptr && *inserted != nullptr) {
          retained = CGImageRetain(*inserted);
        }
      } else {
        retained = rendered;
      }
    }
    if (retained == nullptr) return;

    CGContextSaveGState(paint.ctx);
    if (entry->row.flags.clip_to_bounds()) {
      const float radius =
          entry->border_radius > 0.0f ? entry->border_radius : static_cast<float>(paint.corner_radius);
      clip_cg_bounds(paint.ctx, paint.bounds, radius, entry->corner_curve);
    }
    // `NvApplePaintHostView` uses top-down Y; flip locally around `bounds` so `CGImage` draws upright.
    CGContextTranslateCTM(paint.ctx, paint.bounds.origin.x,
                          paint.bounds.origin.y + paint.bounds.size.height);
    CGContextScaleCTM(paint.ctx, 1.0, -1.0);
    CGContextDrawImage(paint.ctx, CGRectMake(0.0, 0.0, paint.bounds.size.width, paint.bounds.size.height),
                       retained);
    CGContextRestoreGState(paint.ctx);
    CGImageRelease(retained);
  }

  void clear() noexcept override {
    ticker_.clear();
    state_.clear();
    std::lock_guard<std::mutex> lock(cache_mu_);
    cache_.clear();
    metal_.clear();
  }

  void on_memory_pressure(NvMemoryPressureLevel level) noexcept override {
    std::lock_guard<std::mutex> lock(cache_mu_);
    cache_.trim_memory(level);
    metal_.trim_memory(level);
  }

  bool has_payload(uint32_t node_id) const noexcept override {
    return state_.find(node_id) != nullptr;
  }

  size_t payload_byte_length(uint32_t node_id) const noexcept override {
    const auto *entry = state_.find(node_id);
    return entry == nullptr ? 0u : (entry->uniforms_bytes.size() + entry->source_bytes.size());
  }

 private:
  nv::shader_cxx::ShaderPaintState state_;
  nv::apple::LiveNodeTicker ticker_{
      static_cast<uint64_t>(NSEC_PER_SEC / nv::shader_cxx::kTimeQuantizeHz), 2u * NSEC_PER_MSEC};
  mutable std::mutex cache_mu_;
  mutable nv::shader_cxx::ShaderSurfaceCache<CGImageRef, CgImageDestroy> cache_;
  mutable AppleMetalRenderer metal_;
};

}  // namespace

std::shared_ptr<nv::apple::PaintComponent> make_shader_paint_component() {
  return std::make_shared<AppleShaderPaintComponent>();
}

}  // namespace nv::shader::apple
