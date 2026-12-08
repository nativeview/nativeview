// `nv.video_player` Qt 6 Widgets `NativeViewComponent` plugin hosting a session's `QVideoWidget`
// with safe `deleteLater` unmount detachment.
#include <nv/video/qt/component.hpp>

#include <nv/video/helpers.hpp>
#include <nv/video/nv_video_tables.generated.h>

#include <QPointer>
#include <QVBoxLayout>
#include <QWidget>

#include <memory>
#include <unordered_map>
#include <utility>

namespace nv::video_qt {

namespace {

using nv::qt::QtWidgetNativeViewComponent;
using nv::qt::QtWidgetSyncContext;
using nv::video_cxx::VideoPlayerRowState;

class QtVideoComponent final : public QtWidgetNativeViewComponent {
 public:
  struct Entry {
    uint32_t id = 0u;
    QPointer<QWidget> container;
    uint32_t bound_session = 0u;
    uint32_t fit = NV_VIDEO_RESIZE_MODE_CONTAIN;
  };

  explicit QtVideoComponent(std::shared_ptr<QtVideoRegistry> registry)
      : registry_(registry ? std::move(registry) : shared_registry()) {}

  ~QtVideoComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_VIDEO_PLAYER_KEY; }

  void mount_batch(QtWidgetSyncContext&, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QWidget*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto* box = new QWidget();
      auto* layout = new QVBoxLayout(box);
      layout->setContentsMargins(0, 0, 0, 0);
      layout->setSpacing(0);

      auto entry = std::make_unique<Entry>();
      entry->id = it.id;
      entry->container = box;
      entries_[it.id] = std::move(entry);
      *it.handle = box;
    }
  }

  void sync_batch(QtWidgetSyncContext&, const host::SceneReader& scene, const host::SceneTables&,
                  const host::TableReader& table, std::span<const host::SyncItem<QWidget*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) teardown_entry(id);

    VideoPlayerRowState row;
    for (const auto& it : items) {
      const auto found = entries_.find(it.id);
      if (found == entries_.end() || !found->second || found->second->container.isNull()) continue;
      if (!nv::video_cxx::read_player_row(scene, table, it.index, row)) continue;
      Entry& e = *found->second;
      if (e.bound_session != 0u && e.bound_session != row.session_id) {
        detach_session_widget(registry_, e.bound_session, e.container.data());
        e.bound_session = 0u;
      }
      e.fit = row.fit;
      if (row.session_id != 0u) {
        if (attach_session_widget(registry_, row.session_id, e.container.data(), e.fit)) {
          e.bound_session = row.session_id;
        }
      }
    }
  }

  void unmount_batch(QtWidgetSyncContext&, std::span<host::UnmountItem<QWidget*>> items) override {
    for (const auto& it : items) teardown_entry(it.id);
  }

  void clear() noexcept override {
    for (auto& [_, e] : entries_) detach_entry(e.get());
    entries_.clear();
  }

 private:
  void detach_entry(Entry* e) noexcept {
    if (e == nullptr) return;
    if (e->bound_session != 0u) {
      if (!e->container.isNull()) {
        detach_session_widget(registry_, e->bound_session, e->container.data());
      }
      e->bound_session = 0u;
    }
    e->container.clear();
  }

  void teardown_entry(uint32_t id) noexcept {
    const auto it = entries_.find(id);
    if (it == entries_.end()) return;
    detach_entry(it->second.get());
    entries_.erase(it);
  }

  std::shared_ptr<QtVideoRegistry> registry_;
  std::unordered_map<uint32_t, std::unique_ptr<Entry>> entries_;
};

}  // namespace

std::unique_ptr<QtWidgetNativeViewComponent> make_video_component(
    std::shared_ptr<QtVideoRegistry> registry) {
  return std::make_unique<QtVideoComponent>(std::move(registry));
}

}  // namespace nv::video_qt
