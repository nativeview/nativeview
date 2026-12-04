// `nve.image` GTK4 `NativeViewComponent` plugin (`GtkPicture` + bounded-LRU `GdkTexture` cache
// backed by `nve_image_cache_*` C ABI).
#pragma once

#include <NveGtkComponent.hpp>

#include <nve/image/image_source.hpp>
#include <nve/image/paint_state.hpp>

#include <cstddef>
#include <cstdint>
#include <memory>
#include <string_view>
#include <unordered_set>

namespace nve::image_gtk {

/// Bounded-LRU `GdkTexture` cache for `nve.res.image_src` resources: `data:image/...;base64,`,
/// `file://` / absolute-path URLs, and inline encoded image bytes (keyed by content hash).
class GtkTextureLruCache {
 public:
  explicit GtkTextureLruCache(size_t max_entries = 64u);
  ~GtkTextureLruCache();
  GtkTextureLruCache(const GtkTextureLruCache&) = delete;
  GtkTextureLruCache& operator=(const GtkTextureLruCache&) = delete;

  /// Borrowed texture (owned by the cache), decoded on a miss; `nullptr` when undecodable.
  GdkTexture* get(const nve::image::ImageSource& src);
  /// Precomputed-key overload: avoids re-hashing `encoded` bytes or allocating on hits.
  GdkTexture* get(const nve::image::ImageSource& src, std::string_view cache_key);

  void clear();
  [[nodiscard]] size_t size() const noexcept;
  [[nodiscard]] uint64_t hits() const noexcept { return hits_; }
  [[nodiscard]] uint64_t misses() const noexcept { return misses_; }

 private:
  static void evict_texture(uintptr_t handle, void* ctx) noexcept;
  void* cache_ = nullptr;  // owned `NveImageCache*`
  size_t max_entries_;
  uint64_t hits_ = 0u;
  uint64_t misses_ = 0u;
};

/// Realizing `GtkNativeViewComponent` for `nve.image` nodes using native `GtkPicture`.
class GtkImageComponent final : public nve::gtk::GtkNativeViewComponent {
 public:
  explicit GtkImageComponent(size_t max_cache_entries = 64u) : cache_(max_cache_entries) {}

  [[nodiscard]] uint64_t table_key() const noexcept override { return NVE_TABLE_IMAGE_KEY; }
  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables& tables,
                                uint32_t index) const noexcept override;

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables,
                     const host::TableReader& table, std::span<const uint32_t> dirty_owners,
                     std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, bool full) override;

  void mount_batch(nve::gtk::GtkNativeSyncContext& ctx, const host::SceneReader& scene,
                   const host::SceneTables& tables,
                   std::span<host::MountItem<GtkWidget*>> items) override;

  void sync_batch(nve::gtk::GtkNativeSyncContext& ctx, const host::SceneReader& scene,
                  const host::SceneTables& tables, const host::TableReader& table,
                  std::span<const host::SyncItem<GtkWidget*>> items,
                  std::span<const uint32_t> detached_owners) override;

  void unmount_batch(nve::gtk::GtkNativeSyncContext& ctx,
                     std::span<host::UnmountItem<GtkWidget*>> items) override;

  void clear() noexcept override;
  void prune_resources() noexcept override;

  [[nodiscard]] const GtkTextureLruCache& cache() const noexcept { return cache_; }
  [[nodiscard]] const nve::image::ImagePaintState& state() const noexcept { return state_; }

 private:
  static void on_drop(void* ctx, uint32_t node_id) noexcept;
  static void on_update(void* ctx, uint32_t node_id, const nve::image::ImagePaintState::Entry& entry,
                        nve::image::ChangeFlags changes);

  nve::image::ImagePaintState state_;
  GtkTextureLruCache cache_;
  std::unordered_set<uint32_t> mounted_needs_texture_;
  std::unordered_set<uint32_t> pending_texture_resolve_;
};

/// Creates the `nve.image` `GtkNativeViewComponent` plugin.
[[nodiscard]] std::unique_ptr<nve::gtk::GtkNativeViewComponent> make_image_component();

}  // namespace nve::image_gtk
