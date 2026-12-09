// `nv.gpu_surface` GTK4 `GtkNativeViewComponent` plugin (`GtkPicture` + `GdkDmabufTextureBuilder`
// on GTK >= 4.14 + `GdkMemoryTexture` CPU/mapped fallback).
#pragma once

#include <nv/gpu_canvas/frame_store.hpp>
#include <nv/gpu_canvas/nv_gpu_canvas_tables.generated.h>
#include <nv/gtk/component.hpp>

#include <atomic>
#include <cstdint>
#include <memory>
#include <unordered_map>

namespace nv::gpu_canvas::gtk {

/// Realizing `GtkNativeViewComponent` for `nv.gpu_surface` nodes backed by `GtkPicture`.
class GtkGpuSurfaceComponent final : public nv::gtk::GtkNativeViewComponent {
 public:
  explicit GtkGpuSurfaceComponent(nv::gpu_canvas::FrameStore* store = nullptr);
  ~GtkGpuSurfaceComponent() override;

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_GPU_SURFACE_KEY; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables,
                     const host::TableReader& table, std::span<const uint32_t> dirty_owners,
                     std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, bool full) override;

  void mount_batch(nv::gtk::GtkNativeSyncContext& ctx, const host::SceneReader& scene,
                   const host::SceneTables& tables,
                   std::span<host::MountItem<GtkWidget*>> items,
                   host::ResourceLookup resources) override;

  void sync_batch(nv::gtk::GtkNativeSyncContext& ctx, const host::SceneReader& scene,
                  const host::SceneTables& tables, const host::TableReader& table,
                  std::span<const host::SyncItem<GtkWidget*>> items,
                  std::span<const uint32_t> detached_owners) override;

  void unmount_batch(nv::gtk::GtkNativeSyncContext& ctx,
                     std::span<host::UnmountItem<GtkWidget*>> items) override;

  void clear() noexcept override;
  void prune_resources() noexcept override;

  /// Refreshes any mounted `GtkPicture` widgets bound to `surface_id` (must run on GLib main thread).
  void refresh_surface(uint32_t surface_id);

 private:
  struct NodeEntry {
    uint32_t surface_id = 0u;
    uint32_t frame_rev = 0u;
    GtkWidget* widget = nullptr;
    const nv::gpu_canvas::OwnedFrame* last_frame_ptr = nullptr;
  };

  struct ObserverBridge {
    std::atomic<bool> alive{true};
    GtkGpuSurfaceComponent* owner = nullptr;
  };

  void apply_frame_to_entry(NodeEntry& entry);

  nv::gpu_canvas::FrameStoreRef store_;
  std::shared_ptr<ObserverBridge> bridge_;
  uint64_t observer_id_ = 0u;
  std::unordered_map<uint32_t, NodeEntry> entries_;
};

/// Creates the `nv.gpu_surface` `GtkNativeViewComponent` plugin.
[[nodiscard]] std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_gpu_surface_component(
    nv::gpu_canvas::FrameStore* store = nullptr);

}  // namespace nv::gpu_canvas::gtk
