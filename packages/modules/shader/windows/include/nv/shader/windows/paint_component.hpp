// `nv.shader` Windows `PaintComponent` plugin (`nv::shader_windows`).
#pragma once

#include <nv/shader/paint_state.hpp>
#include <nv/shader/windows/hlsl_renderer.hpp>
#include <nv/windows/component.hpp>

#include <cstddef>
#include <cstdint>
#include <memory>
#include <vector>

#if defined(_WIN32)
#include <d2d1.h>
#endif

namespace nv::shader_windows {

#if defined(_WIN32)
/// COM release functor for cached `ID2D1Bitmap*` entries.
struct D2DBitmapDeleter {
  void operator()(ID2D1Bitmap*& bitmap) const noexcept {
    if (bitmap != nullptr) {
      bitmap->Release();
      bitmap = nullptr;
    }
  }
};
#endif

/// `nv.shader` Windows Direct2D `PaintComponent` backed by `nv::shader_cxx` and a bounded
/// `ID2D1Bitmap` LRU cache with automatic render-target / device-lost cleanup.
class WinShaderPaintComponent final : public nv::win::WinPaintComponent {
 public:
  explicit WinShaderPaintComponent(size_t max_entries = shader_cxx::kDefaultSurfaceCacheMaxEntries,
                                   size_t max_bytes = shader_cxx::kDefaultSurfaceCacheMaxBytes) noexcept;
  ~WinShaderPaintComponent() noexcept override;

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_SHADER_DESC.key; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  uint32_t live_paint_interval_ms() const noexcept override { return shader_cxx::kFrameIntervalMs; }
  void set_reduced_motion(bool reduced) noexcept override { state_.set_reduced_motion(reduced); }
  [[nodiscard]] bool has_live_paint() const noexcept override { return state_.has_live_nodes(); }
  void invalidate_live_nodes(host::PaintInvalidator invalidator) noexcept override {
    state_.invalidate_live_nodes(invalidator);
  }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full) override;

  bool paint(nv::win::WinPaintContext& ctx, uint32_t node_id, const NvLayoutRect& content_rect) override;

  void clear() noexcept override;
  void prune_resources() noexcept override;
  void on_memory_pressure(NvMemoryPressureLevel level) noexcept override;

  /// Explicitly trims cached Direct2D bitmaps according to OS memory pressure.
  void trim_memory(NvMemoryPressureLevel level) noexcept;

  /// Returns the cached `ShaderSourceView::content_hash()` tracked for `node_id` (0 if absent/preset).
  [[nodiscard]] uint64_t tracked_source_hash(uint32_t node_id) const noexcept {
    return state_.source_hash(node_id);
  }

  /// Returns `true` when `node_id` has a decoded custom HLSL source attached.
  [[nodiscard]] bool has_custom_hlsl_source(uint32_t node_id) const noexcept {
    const auto* e = state_.find(node_id);
    return e != nullptr && e->row.preset == shader_cxx::ShaderPreset::Custom && e->source_view.has_value() &&
           e->source_view->hlsl().has_value();
  }

#if defined(_WIN32)
  [[nodiscard]] size_t cached_bitmap_count() const noexcept { return cache_.size(); }
  [[nodiscard]] size_t cached_bitmap_bytes() const noexcept { return cache_.total_bytes(); }
  [[nodiscard]] size_t cached_hlsl_program_count() const noexcept { return hlsl_renderer_.cached_program_count(); }
#endif

 private:
  shader_cxx::ShaderPaintState state_;
#if defined(_WIN32)
  void bind_target(ID2D1RenderTarget* rt) noexcept;
  void release_target() noexcept;
  [[nodiscard]] ID2D1Bitmap* rasterize_bitmap(ID2D1RenderTarget* rt, const shader_cxx::ShaderPaintState::Entry& entry,
                                              uint32_t w, uint32_t h, float time_s, float scale);

  // `target_` holds a COM reference (`AddRef`/`Release`) so destroyed render-target addresses
  // cannot be reused and alias stale bitmaps across device-lost. Declared before `cache_` so
  // cached bitmaps are always released before the render target that owns them.
  ID2D1RenderTarget* target_ = nullptr;
  shader_cxx::ShaderSurfaceCache<ID2D1Bitmap*, D2DBitmapDeleter> cache_;
  D3D11HlslRenderer hlsl_renderer_;
  std::vector<uint8_t> scratch_bgra_;
#endif
};

/// Factory creating the Windows Direct2D `nv.shader` `PaintComponent`.
[[nodiscard]] std::unique_ptr<nv::win::WinPaintComponent> make_shader_paint_component();

}  // namespace nv::shader_windows
