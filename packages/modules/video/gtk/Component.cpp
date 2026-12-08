// `nv.video_player` GTK4 `NativeViewComponent` plugin mounting `GtkPicture` bound to a GStreamer
// session's `GdkPaintable`.
#include <nv/video/gtk/component.hpp>

#include <nv/video/helpers.hpp>
#include <nv/video/nv_video_tables.generated.h>

#include <memory>
#include <unordered_map>
#include <utility>

namespace nv::video_gtk {

namespace {

using nv::gtk::GtkNativeSyncContext;
using nv::gtk::GtkNativeViewComponent;
using nv::video_cxx::VideoPlayerRowState;

GtkContentFit to_gtk_fit(uint32_t fit) noexcept {
  switch (fit) {
    case NV_VIDEO_RESIZE_MODE_COVER: return GTK_CONTENT_FIT_COVER;
    case NV_VIDEO_RESIZE_MODE_FILL: return GTK_CONTENT_FIT_FILL;
    default: return GTK_CONTENT_FIT_CONTAIN;
  }
}

class GtkVideoComponent final : public GtkNativeViewComponent {
 public:
  struct Entry {
    uint32_t id = 0u;
    GtkWidget* picture = nullptr;
    uint32_t bound_session = 0u;
    uint32_t fit = NV_VIDEO_RESIZE_MODE_CONTAIN;
  };

  explicit GtkVideoComponent(std::shared_ptr<GtkVideoRegistry> registry)
      : registry_(registry ? std::move(registry) : shared_registry()) {}

  ~GtkVideoComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_VIDEO_PLAYER_KEY; }

  void mount_batch(GtkNativeSyncContext&, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<GtkWidget*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      GtkWidget* pic = gtk_picture_new();
      gtk_picture_set_content_fit(GTK_PICTURE(pic), GTK_CONTENT_FIT_CONTAIN);
      gtk_picture_set_can_shrink(GTK_PICTURE(pic), TRUE);
      gtk_widget_set_hexpand(pic, TRUE);
      gtk_widget_set_vexpand(pic, TRUE);

      auto entry = std::make_unique<Entry>();
      entry->id = it.id;
      entry->picture = pic;
      g_object_add_weak_pointer(G_OBJECT(pic), reinterpret_cast<gpointer*>(&entry->picture));
      entries_[it.id] = std::move(entry);
      *it.handle = pic;
    }
  }

  void sync_batch(GtkNativeSyncContext&, const host::SceneReader& scene, const host::SceneTables&,
                  const host::TableReader& table, std::span<const host::SyncItem<GtkWidget*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) teardown_entry(id);

    VideoPlayerRowState row;
    for (const auto& it : items) {
      const auto found = entries_.find(it.id);
      if (found == entries_.end() || !found->second || found->second->picture == nullptr) continue;
      if (!nv::video_cxx::read_player_row(scene, table, it.index, row)) continue;
      Entry& e = *found->second;
      if (e.fit != row.fit) {
        e.fit = row.fit;
        gtk_picture_set_content_fit(GTK_PICTURE(e.picture), to_gtk_fit(e.fit));
      }
      if (e.bound_session != 0u && e.bound_session != row.session_id) {
        detach_session_picture(registry_, e.bound_session, e.picture);
        e.bound_session = 0u;
      }
      if (row.session_id != 0u) {
        if (attach_session_picture(registry_, row.session_id, e.picture)) {
          e.bound_session = row.session_id;
        }
      }
    }
  }

  void unmount_batch(GtkNativeSyncContext&, std::span<host::UnmountItem<GtkWidget*>> items) override {
    for (const auto& it : items) teardown_entry(it.id);
  }

  void clear() noexcept override {
    for (auto& [_, e] : entries_) detach_and_disconnect(e.get());
    entries_.clear();
  }

 private:
  void detach_and_disconnect(Entry* e) noexcept {
    if (e == nullptr) return;
    if (e->bound_session != 0u) {
      if (e->picture != nullptr) {
        detach_session_picture(registry_, e->bound_session, e->picture);
      }
      e->bound_session = 0u;
    }
    if (e->picture != nullptr) {
      g_object_remove_weak_pointer(G_OBJECT(e->picture), reinterpret_cast<gpointer*>(&e->picture));
      e->picture = nullptr;
    }
  }

  void teardown_entry(uint32_t id) noexcept {
    const auto it = entries_.find(id);
    if (it == entries_.end()) return;
    detach_and_disconnect(it->second.get());
    entries_.erase(it);
  }

  std::shared_ptr<GtkVideoRegistry> registry_;
  std::unordered_map<uint32_t, std::unique_ptr<Entry>> entries_;
};

}  // namespace

std::unique_ptr<GtkNativeViewComponent> make_video_component(
    std::shared_ptr<GtkVideoRegistry> registry) {
  return std::make_unique<GtkVideoComponent>(std::move(registry));
}

}  // namespace nv::video_gtk
