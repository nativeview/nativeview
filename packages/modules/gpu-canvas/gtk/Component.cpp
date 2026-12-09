// `nv.gpu_surface` GTK4 `GtkNativeViewComponent` (`GtkPicture` + DMA-BUF / memory texture upload).
#include <nv/gpu_canvas/gtk/component.hpp>

#include <nv/gtk/host.hpp>

#include <cstdint>
#include <memory>
#include <utility>

namespace nv::gpu_canvas::gtk {

namespace {

using nv::gpu_canvas::CpuPixelView;
using nv::gpu_canvas::FrameKind;
using nv::gpu_canvas::FrameStore;
using nv::gpu_canvas::GpuBackingMask;
using nv::gpu_canvas::OwnedFrame;
using nv::hybrid::GpuSurfacePixelFormat;

#if GTK_CHECK_VERSION(4, 14, 0) && defined(__linux__)
constexpr uint32_t kDrmFormatArgb8888 = 0x34325241u;  // 'AR24' -> B8G8R8A8 little-endian
constexpr uint32_t kDrmFormatAbgr8888 = 0x34324241u;  // 'AB24' -> R8G8B8A8 little-endian

void destroy_owned_frame_holder(gpointer data) noexcept {
  delete static_cast<std::shared_ptr<const OwnedFrame>*>(data);
}

GdkTexture* try_build_dmabuf_texture(const std::shared_ptr<const OwnedFrame>& frame) {
  if (!frame || frame->kind() != FrameKind::DmaBuf || frame->dmabuf_fd() < 0) return nullptr;
  GdkDisplay* display = gdk_display_get_default();
  if (display == nullptr) return nullptr;
  GdkDmabufTextureBuilder* builder = gdk_dmabuf_texture_builder_new();
  if (builder == nullptr) return nullptr;

  const uint32_t fourcc =
      (frame->pixel_format() == GpuSurfacePixelFormat::Rgba8) ? kDrmFormatAbgr8888
                                                              : kDrmFormatArgb8888;
  gdk_dmabuf_texture_builder_set_display(builder, display);
  gdk_dmabuf_texture_builder_set_width(builder, frame->width());
  gdk_dmabuf_texture_builder_set_height(builder, frame->height());
  gdk_dmabuf_texture_builder_set_fourcc(builder, fourcc);
  gdk_dmabuf_texture_builder_set_modifier(builder, frame->aux_handle());
  gdk_dmabuf_texture_builder_set_premultiplied(builder, FALSE);
  gdk_dmabuf_texture_builder_set_n_planes(builder, 1u);
  gdk_dmabuf_texture_builder_set_fd(builder, 0u, frame->dmabuf_fd());
  gdk_dmabuf_texture_builder_set_offset(builder, 0u, 0u);
  gdk_dmabuf_texture_builder_set_stride(builder, 0u, frame->stride_bytes());

  // Retain `OwnedFrame` (and its duplicated DMA-BUF FD) for the exact lifetime of the `GdkTexture`.
  // GTK4 does NOT invoke the destroy notify on failure, so delete `holder` when `tex == nullptr`.
  auto* holder = new std::shared_ptr<const OwnedFrame>(frame);
  GError* err = nullptr;
  GdkTexture* tex =
      gdk_dmabuf_texture_builder_build(builder, &destroy_owned_frame_holder, holder, &err);
  g_clear_error(&err);
  g_object_unref(builder);
  if (tex == nullptr) {
    delete holder;
  }
  return tex;
}
#endif

GdkTexture* build_texture_for_frame(const std::shared_ptr<const OwnedFrame>& frame) {
  if (!frame) return nullptr;
#if GTK_CHECK_VERSION(4, 14, 0) && defined(__linux__)
  if (frame->kind() == FrameKind::DmaBuf) {
    if (GdkTexture* dmabuf_tex = try_build_dmabuf_texture(frame); dmabuf_tex != nullptr) {
      return dmabuf_tex;
    }
  }
#endif
  const CpuPixelView view = frame->map_cpu_readonly();
  if (!view.valid()) return nullptr;
  GBytes* bytes = g_bytes_new(view.data(), view.byte_size());
  if (bytes == nullptr) return nullptr;
  const GdkMemoryFormat fmt = (view.pixel_format() == GpuSurfacePixelFormat::Bgra8)
                                  ? GDK_MEMORY_B8G8R8A8
                                  : GDK_MEMORY_R8G8B8A8;
  GdkTexture* tex = gdk_memory_texture_new(static_cast<int>(view.width()),
                                           static_cast<int>(view.height()), fmt, bytes,
                                           view.stride_bytes());
  g_bytes_unref(bytes);
  return tex;
}

struct IdleDrainPayload {
  std::shared_ptr<void> bridge_ref;
  void (*invoke)(void*) = nullptr;
};

gboolean on_idle_drain(gpointer data) {
  auto* payload = static_cast<IdleDrainPayload*>(data);
  if (payload != nullptr && payload->invoke != nullptr && payload->bridge_ref) {
    payload->invoke(payload->bridge_ref.get());
  }
  return G_SOURCE_REMOVE;
}

void destroy_idle_payload(gpointer data) {
  delete static_cast<IdleDrainPayload*>(data);
}

}  // namespace

GpuBackingMask gtk_supported_backings() noexcept {
#if GTK_CHECK_VERSION(4, 14, 0) && defined(__linux__)
  return GpuBackingMask::DmaBuf | GpuBackingMask::Cpu;
#elif defined(__APPLE__)
  return GpuBackingMask::IoSurface | GpuBackingMask::Cpu;
#else
  return GpuBackingMask::Cpu;
#endif
}

GtkGpuSurfaceComponent::GtkGpuSurfaceComponent(FrameStore* store)
    : store_([store]() {
        FrameStore* resolved = (store != nullptr) ? store : &FrameStore::shared();
        resolved->set_supported_backings(gtk_supported_backings());
        return resolved->weak_ref();
      }()),
      bridge_(std::make_shared<ObserverBridge>()) {
  bridge_->owner = this;
  std::weak_ptr<ObserverBridge> weak_bridge = bridge_;
  observer_id_ = store_.add_observer([weak_bridge](uint32_t surface_id) {
    if (surface_id == 0u) return;
    auto strong = weak_bridge.lock();
    if (!strong || !strong->alive.load(std::memory_order_acquire)) return;
    bool should_schedule = false;
    {
      std::lock_guard<std::mutex> lock(strong->pending_mutex);
      strong->pending_surfaces.insert(surface_id);
      if (!strong->idle_scheduled) {
        strong->idle_scheduled = true;
        should_schedule = true;
      }
    }
    if (!should_schedule) return;
    auto* payload = new IdleDrainPayload{};
    payload->bridge_ref = std::move(strong);
    payload->invoke = [](void* raw_bridge) {
      auto* b = static_cast<ObserverBridge*>(raw_bridge);
      if (b == nullptr) return;
      if (b->alive.load(std::memory_order_acquire) && b->owner != nullptr) {
        b->owner->drain_pending_on_main();
      } else {
        std::lock_guard<std::mutex> lock(b->pending_mutex);
        b->pending_surfaces.clear();
        b->idle_scheduled = false;
      }
    };
    g_idle_add_full(G_PRIORITY_DEFAULT_IDLE, &on_idle_drain, payload, &destroy_idle_payload);
  });
}

GtkGpuSurfaceComponent::~GtkGpuSurfaceComponent() {
  if (bridge_) {
    bridge_->alive.store(false, std::memory_order_release);
    bridge_->owner = nullptr;
  }
  if (observer_id_ != 0u) {
    store_.remove_observer(observer_id_);
    observer_id_ = 0u;
  }
  clear();
}

void GtkGpuSurfaceComponent::drain_pending_on_main() {
  std::unordered_set<uint32_t> batch;
  {
    std::lock_guard<std::mutex> lock(bridge_->pending_mutex);
    batch.swap(bridge_->pending_surfaces);
    bridge_->idle_scheduled = false;
  }
  for (const uint32_t sid : batch) {
    refresh_surface(sid);
  }
}

void GtkGpuSurfaceComponent::prepare_batch(const host::SceneReader& scene,
                                           const host::SceneTables&,
                                           const host::TableReader& table,
                                           std::span<const uint32_t> dirty_owners,
                                           std::span<const uint32_t> detached_owners,
                                           std::span<const uint32_t>,
                                           host::ResourceBinder&,
                                           host::ResourceLookup,
                                           bool full) {
  if (full) {
    std::unordered_map<uint32_t, NodeEntry> next;
    for (uint32_t r = 0u, n = table.row_count(); r < n; ++r) {
      const auto owner_id = table.owner(r);
      if (!owner_id) continue;
      const uint32_t nid = *owner_id;
      const uint32_t idx = host::node_index(nid);
      if (!scene.is_live(idx) || scene.node_id(idx) != nid) continue;
      NodeEntry entry{};
      if (const auto it = entries_.find(nid); it != entries_.end()) {
        entry = std::move(it->second);
      }
      const uint32_t new_sid = table.bits(r, NV_TABLE_GPU_SURFACE_SURFACE_ID).value_or(0u);
      if (entry.surface_id != new_sid) {
        entry.last_frame_uid = 0u;
      }
      entry.surface_id = new_sid;
      entry.frame_rev = table.bits(r, NV_TABLE_GPU_SURFACE_FRAME_REV).value_or(0u);
      next.emplace(nid, std::move(entry));
    }
    entries_ = std::move(next);
    return;
  }

  for (const uint32_t nid : detached_owners) {
    entries_.erase(nid);
  }
  for (const uint32_t nid : dirty_owners) {
    const uint32_t idx = host::node_index(nid);
    const auto row = (scene.is_live(idx) && scene.node_id(idx) == nid) ? table.row_of_node(idx)
                                                                        : std::nullopt;
    if (!row) {
      entries_.erase(nid);
      continue;
    }
    NodeEntry& entry = entries_[nid];
    const uint32_t new_sid = table.bits(*row, NV_TABLE_GPU_SURFACE_SURFACE_ID).value_or(0u);
    if (entry.surface_id != new_sid) {
      entry.last_frame_uid = 0u;
    }
    entry.surface_id = new_sid;
    entry.frame_rev = table.bits(*row, NV_TABLE_GPU_SURFACE_FRAME_REV).value_or(0u);
  }
}

void GtkGpuSurfaceComponent::mount_batch(nv::gtk::GtkNativeSyncContext&,
                                         const host::SceneReader&,
                                         const host::SceneTables&,
                                         std::span<host::MountItem<GtkWidget*>> items,
                                         host::ResourceLookup) {
  for (const auto& item : items) {
    GtkWidget* w = gtk_picture_new();
    gtk_picture_set_can_shrink(GTK_PICTURE(w), TRUE);
#if GTK_CHECK_VERSION(4, 8, 0)
    gtk_picture_set_content_fit(GTK_PICTURE(w), GTK_CONTENT_FIT_CONTAIN);
#endif
    *item.handle = w;
    NodeEntry& entry = entries_[item.id];
    entry.widget.set(w);
    entry.last_frame_uid = 0u;
  }
}

void GtkGpuSurfaceComponent::apply_frame_to_entry(NodeEntry& entry) {
  GtkWidget* w = entry.widget.lock();
  if (w == nullptr) return;
  if (!GTK_IS_PICTURE(w)) {
    g_object_unref(w);
    return;
  }
  const auto frame = (entry.surface_id != 0u) ? store_.latest(entry.surface_id) : nullptr;
  const uint64_t frame_uid = frame ? frame->uid() : 0u;
  if (frame_uid == entry.last_frame_uid &&
      (frame != nullptr || gtk_picture_get_paintable(GTK_PICTURE(w)) == nullptr)) {
    g_object_unref(w);
    return;
  }
  if (!frame) {
    gtk_picture_set_paintable(GTK_PICTURE(w), nullptr);
    entry.last_frame_uid = 0u;
    g_object_unref(w);
    return;
  }
  GdkTexture* tex = build_texture_for_frame(frame);
  if (tex != nullptr) {
    gtk_picture_set_paintable(GTK_PICTURE(w), GDK_PAINTABLE(tex));
    entry.last_frame_uid = frame_uid;
    g_object_unref(tex);
  } else {
    gtk_picture_set_paintable(GTK_PICTURE(w), nullptr);
    entry.last_frame_uid = 0u;
  }
  g_object_unref(w);
}

void GtkGpuSurfaceComponent::sync_batch(nv::gtk::GtkNativeSyncContext&,
                                        const host::SceneReader&,
                                        const host::SceneTables&,
                                        const host::TableReader&,
                                        std::span<const host::SyncItem<GtkWidget*>> items,
                                        std::span<const uint32_t> detached_owners) {
  for (const uint32_t nid : detached_owners) {
    entries_.erase(nid);
  }
  for (const auto& item : items) {
    if (item.handle == nullptr || *item.handle == nullptr) continue;
    const auto it = entries_.find(item.id);
    if (it == entries_.end()) continue;
    it->second.widget.set(*item.handle);
    apply_frame_to_entry(it->second);
  }
}

void GtkGpuSurfaceComponent::unmount_batch(nv::gtk::GtkNativeSyncContext&,
                                           std::span<host::UnmountItem<GtkWidget*>> items) {
  for (const auto& item : items) {
    if (const auto it = entries_.find(item.id); it != entries_.end()) {
      if (GtkWidget* w = it->second.widget.lock()) {
        if (GTK_IS_PICTURE(w)) {
          gtk_picture_set_paintable(GTK_PICTURE(w), nullptr);
        }
        g_object_unref(w);
      }
      it->second.widget.set(nullptr);
      it->second.last_frame_uid = 0u;
    }
  }
}

void GtkGpuSurfaceComponent::clear() noexcept {
  for (auto& [_, entry] : entries_) {
    if (GtkWidget* w = entry.widget.lock()) {
      if (GTK_IS_PICTURE(w)) {
        gtk_picture_set_paintable(GTK_PICTURE(w), nullptr);
      }
      g_object_unref(w);
    }
    entry.widget.set(nullptr);
  }
  entries_.clear();
}

void GtkGpuSurfaceComponent::prune_resources() noexcept {
  for (auto& [_, entry] : entries_) {
    if (GtkWidget* w = entry.widget.lock()) {
      if (GTK_IS_PICTURE(w)) {
        gtk_picture_set_paintable(GTK_PICTURE(w), nullptr);
      }
      g_object_unref(w);
    }
    entry.last_frame_uid = 0u;
  }
}

void GtkGpuSurfaceComponent::refresh_surface(uint32_t surface_id) {
  if (surface_id == 0u) return;
  for (auto& [_, entry] : entries_) {
    if (entry.surface_id == surface_id) {
      apply_frame_to_entry(entry);
    }
  }
}

std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_gpu_surface_component(FrameStore* store) {
  return std::make_unique<GtkGpuSurfaceComponent>(store);
}

}  // namespace nv::gpu_canvas::gtk
