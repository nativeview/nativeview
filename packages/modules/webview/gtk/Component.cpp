// `nv.web_view` GTK4 `NativeViewComponent` plugin mounting the session's `WebKitWebView` inside a
// `GtkBox` node with safe detach/re-attach and destroy cleanup.
#include <nv/webview/gtk/component.hpp>

#include <nv/webview/helpers.hpp>
#include <nv/webview/nv_webview_tables.generated.h>

#include <memory>
#include <unordered_map>
#include <utility>

static_assert(NV_TABLE_WEB_VIEW_EVENTS_WORD == 0xFFu,
              "WebView table must carry zero table events (events live on Direct-FFI 0x001B)");

namespace nv::webview_gtk {

namespace {

using nv::gtk::GtkNativeSyncContext;
using nv::gtk::GtkNativeViewComponent;
using nv::webview_cxx::WebViewRowState;

class GtkWebViewComponent final : public GtkNativeViewComponent {
 public:
  struct Entry {
    uint32_t id = 0u;
    GtkWidget* box = nullptr;
    uint32_t bound_session = 0u;
    bool scrollable = true;
  };

  explicit GtkWebViewComponent(std::shared_ptr<GtkWebViewRegistry> registry)
      : registry_(registry ? std::move(registry) : shared_registry()) {}

  ~GtkWebViewComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_WEB_VIEW_KEY; }

  void mount_batch(GtkNativeSyncContext&, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<GtkWidget*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      GtkWidget* box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
      gtk_widget_set_overflow(box, GTK_OVERFLOW_HIDDEN);
      gtk_widget_set_hexpand(box, TRUE);
      gtk_widget_set_vexpand(box, TRUE);

      auto entry = std::make_unique<Entry>();
      entry->id = it.id;
      entry->box = box;
      g_object_add_weak_pointer(G_OBJECT(box), reinterpret_cast<gpointer*>(&entry->box));
      entries_[it.id] = std::move(entry);
      *it.handle = box;
    }
  }

  void sync_batch(GtkNativeSyncContext&, const host::SceneReader& scene, const host::SceneTables&,
                  const host::TableReader& table, std::span<const host::SyncItem<GtkWidget*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) teardown_entry(id);

    WebViewRowState row;
    for (const auto& it : items) {
      const auto found = entries_.find(it.id);
      if (found == entries_.end() || !found->second || found->second->box == nullptr) continue;
      if (!nv::webview_cxx::read_view_row(scene, table, it.index, row)) continue;
      Entry& e = *found->second;
      if (e.bound_session != 0u && e.bound_session != row.session_id) {
        detach_session_widget(registry_, e.bound_session, e.box);
        e.bound_session = 0u;
      }
      e.scrollable = row.scrollable;
      if (row.session_id != 0u) {
        if (attach_session_widget(registry_, row.session_id, e.box, e.scrollable)) {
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
      if (e->box != nullptr) {
        detach_session_widget(registry_, e->bound_session, e->box);
      }
      e->bound_session = 0u;
    }
    if (e->box != nullptr) {
      g_object_remove_weak_pointer(G_OBJECT(e->box), reinterpret_cast<gpointer*>(&e->box));
      e->box = nullptr;
    }
  }

  void teardown_entry(uint32_t id) noexcept {
    const auto it = entries_.find(id);
    if (it == entries_.end()) return;
    detach_and_disconnect(it->second.get());
    entries_.erase(it);
  }

  std::shared_ptr<GtkWebViewRegistry> registry_;
  std::unordered_map<uint32_t, std::unique_ptr<Entry>> entries_;
};

}  // namespace

std::unique_ptr<GtkNativeViewComponent> make_webview_component(
    std::shared_ptr<GtkWebViewRegistry> registry) {
  return std::make_unique<GtkWebViewComponent>(std::move(registry));
}

}  // namespace nv::webview_gtk
