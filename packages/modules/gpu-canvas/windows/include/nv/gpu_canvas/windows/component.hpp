// `nv.gpu_surface` Windows `WinPaintComponent` plugin: portable snapshot preparation + D3D11/D2D1
// `OpenSharedResource1` probe, `ID2D1Bitmap` CPU fallback, FrameStore observer invalidation, and
// `prune_resources()` device-lost recovery under `#if defined(_WIN32)`.
#pragma once

#include <nv/gpu_canvas/frame_store.hpp>
#include <nv/gpu_canvas/nv_gpu_canvas_tables.generated.h>
#include <nv/windows/component.hpp>

#include <atomic>
#include <cstdint>
#include <functional>
#include <memory>
#include <mutex>
#include <unordered_map>
#include <unordered_set>
#include <vector>

#if defined(_WIN32)
#include <d2d1_1.h>
#include <d3d11_1.h>
#include <wrl/client.h>
#endif

namespace nv::gpu_canvas::windows {

/// Returns the backing mask supported by the Windows D3D11/D2D1 paint component.
[[nodiscard]] nv::gpu_canvas::GpuBackingMask windows_supported_backings() noexcept;

/// Realizing `WinPaintComponent` for `nv.gpu_surface` nodes.
class WinGpuSurfacePaintComponent final : public nv::win::WinPaintComponent {
 public:
  explicit WinGpuSurfacePaintComponent(nv::gpu_canvas::FrameStore* store = nullptr);
  ~WinGpuSurfacePaintComponent() override;

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_GPU_SURFACE_KEY; }
  [[nodiscard]] bool has_live_paint() const noexcept override;
  void invalidate_live_nodes(host::PaintInvalidator invalidator) noexcept override;

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables,
                     const host::TableReader& table, std::span<const uint32_t> dirty_owners,
                     std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator,
                     bool full) override;

  bool paint(nv::win::WinPaintContext& ctx, uint32_t node_id,
             const NvLayoutRect& content_rect) override;

  void clear() noexcept override;
  void prune_resources() noexcept override;

  /// Optional thread-safe wake callback invoked (outside internal locks) when a watched surface
  /// is published, removed, or torn down so hosts can trigger an immediate repaint.
  void set_on_surface_dirty(std::function<void(uint32_t)> callback);

  /// Returns the `surface_id` currently bound to `node_id`, or `0` if unbound.
  [[nodiscard]] uint32_t surface_id_for(uint32_t node_id) const noexcept;

  /// Returns the number of cached GPU/CPU bitmaps currently retained (0 after `prune_resources()`).
  [[nodiscard]] size_t cached_bitmap_count() const noexcept;

 private:
  struct NodeEntry {
    uint32_t surface_id = 0u;
    uint32_t frame_rev = 0u;
  };

  struct ObserverBridge {
    std::atomic<bool> alive{true};
    std::atomic<bool> has_dirty{false};
    std::mutex mutex;
    std::unordered_set<uint32_t> dirty_surfaces;
    std::function<void(uint32_t)> on_dirty;
  };

#if defined(_WIN32)
  struct CachedBitmap {
    uint64_t frame_uid = 0u;
    Microsoft::WRL::ComPtr<ID2D1Bitmap> bitmap;
  };

  bool ensure_d3d11_device() noexcept;
  void reset_d3d11_device() noexcept;
  ID2D1Bitmap* resolve_bitmap(nv::win::WinPaintContext& ctx, uint32_t node_id,
                              const std::shared_ptr<const nv::gpu_canvas::OwnedFrame>& frame);
  Microsoft::WRL::ComPtr<ID2D1Bitmap> upload_cpu_bitmap(
      ID2D1RenderTarget* rt, const nv::gpu_canvas::CpuPixelView& view);
  Microsoft::WRL::ComPtr<ID2D1Bitmap> import_shared_handle_bitmap(
      nv::win::WinPaintContext& ctx, const nv::gpu_canvas::OwnedFrame& frame);

  ID2D1RenderTarget* bound_rt_ = nullptr;
  Microsoft::WRL::ComPtr<ID3D11Device1> d3d11_device_;
  Microsoft::WRL::ComPtr<ID3D11DeviceContext> d3d11_context_;
  std::unordered_map<uint32_t, CachedBitmap> bitmaps_;
  std::vector<uint8_t> scratch_pbgra_;
#endif

  nv::gpu_canvas::FrameStoreRef store_;
  std::shared_ptr<ObserverBridge> bridge_;
  uint64_t observer_id_ = 0u;
  std::unordered_map<uint32_t, NodeEntry> entries_;
};

/// Creates the `nv.gpu_surface` `WinPaintComponent` plugin.
[[nodiscard]] std::unique_ptr<nv::win::WinPaintComponent> make_gpu_surface_component(
    nv::gpu_canvas::FrameStore* store = nullptr);

}  // namespace nv::gpu_canvas::windows
