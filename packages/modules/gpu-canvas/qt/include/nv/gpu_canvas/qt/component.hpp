// `nv.gpu_surface` Qt 6 `QtPaintComponent` plugin (shared by Qt Widgets & Qt Quick):
// paints CPU frames and zero-copy locked GPU frames (e.g. macOS `IOSurfaceLock` via
// `OwnedFrame::map_cpu_readonly()`) with `ImageFit::Contain` aspect-fit via `QPainter`.
#pragma once

#include <nv/gpu_canvas/frame_store.hpp>
#include <nv/gpu_canvas/nv_gpu_canvas_tables.generated.h>
#include <nv/qt/component.hpp>

#include <atomic>
#include <cstdint>
#include <memory>
#include <unordered_map>

namespace nv::gpu_canvas::qt {

/// Realizing `QtPaintComponent` for `nv.gpu_surface` nodes.
class QtGpuSurfacePaintComponent final : public nv::qt::QtPaintComponent {
 public:
  explicit QtGpuSurfacePaintComponent(nv::gpu_canvas::FrameStore* store = nullptr);
  ~QtGpuSurfacePaintComponent() override;

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_GPU_SURFACE_KEY; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables,
                     const host::TableReader& table, std::span<const uint32_t> dirty_owners,
                     std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator,
                     bool full) override;

  bool paint(nv::qt::QtPaintContext& ctx, uint32_t node_id,
             const NvLayoutRect& content_rect) override;

  void attach_host(nv::qt::QtHost* host) noexcept override { host_ = host; }
  void clear() noexcept override;
  void prune_resources() noexcept override;

  /// Invalidates any nodes bound to `surface_id` (must run on the Qt GUI thread).
  void invalidate_surface(uint32_t surface_id);

  /// Returns the `surface_id` currently bound to `node_id`, or `0` if unbound.
  [[nodiscard]] uint32_t surface_id_for(uint32_t node_id) const noexcept;

 private:
  struct NodeEntry {
    uint32_t surface_id = 0u;
    uint32_t frame_rev = 0u;
  };

  struct ObserverBridge {
    std::atomic<bool> alive{true};
    QtGpuSurfacePaintComponent* owner = nullptr;
  };

  nv::gpu_canvas::FrameStoreRef store_;
  nv::qt::QtHost* host_ = nullptr;
  std::shared_ptr<ObserverBridge> bridge_;
  uint64_t observer_id_ = 0u;
  std::unordered_map<uint32_t, NodeEntry> entries_;
};

/// Creates the `nv.gpu_surface` `QtPaintComponent` plugin.
[[nodiscard]] std::unique_ptr<nv::qt::QtPaintComponent> make_gpu_surface_component(
    nv::gpu_canvas::FrameStore* store = nullptr);

}  // namespace nv::gpu_canvas::qt
