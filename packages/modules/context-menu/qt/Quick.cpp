// `nv.context_menu` Qt Quick `NativeViewComponent` plugin (child-hosting `QQuickItem` + `QMenu`).
#include <nv/context_menu/qt/component.hpp>

#include <nv/context_menu/nv_context_menu_tables.generated.h>
#include <nv/context_menu/state.hpp>

#include <QContextMenuEvent>
#include <QMenu>
#include <QPointer>
#include <QQuickItem>
#include <QQuickWindow>

#include <array>
#include <memory>
#include <unordered_map>

namespace nv::context_menu_qt {

namespace {

using nv::context_menu::ContextMenuResolvedState;
using nv::context_menu::MenuItem;
using nv::context_menu::MenuItemState;
using nv::qt::QtHost;
using nv::qt::QtQuickNativeViewComponent;
using nv::qt::QtQuickSyncContext;

struct QuickContextMenuEntry {
  QtHost* host = nullptr;
  uint32_t id = 0u;
  QPointer<QQuickItem> item;
  ContextMenuResolvedState state;
};

void dispatch_quick_event(QuickContextMenuEntry& e, uint32_t event_id, uint32_t w0 = 0u) {
  if (e.host == nullptr) return;
  const std::array<uint32_t, 6> words{w0, 0u, 0u, 0u, 0u, 0u};
  (void)e.host->dispatch_table_event(NV_TABLE_CONTEXT_MENU_KEY, e.id, event_id, words);
}

void fill_quick_qmenu(QuickContextMenuEntry& e, QMenu* menu, const std::vector<MenuItem>& items) {
  for (const auto& it : items) {
    if (it.kind == nv::context_menu::kElementSeparator) {
      menu->addSeparator();
    } else if (it.kind == nv::context_menu::kElementDeferred) {
      if (const auto* resolved = e.state.deferred.find(it.id)) {
        fill_quick_qmenu(e, menu, *resolved);
      } else {
        QAction* loading = menu->addAction(QStringLiteral("Loading\u2026"));
        loading->setEnabled(false);
        dispatch_quick_event(e, NV_CONTEXT_MENU_EVENT_DEFERRED_REQUEST, it.id);
      }
    } else if (it.kind == nv::context_menu::kElementAction) {
      if (it.is_hidden()) continue;
      QAction* act = menu->addAction(nv::qt::scene_string(it.title));
      act->setEnabled(!it.is_disabled());
      if (it.state == MenuItemState::On) {
        act->setCheckable(true);
        act->setChecked(true);
      }
      const uint32_t item_id = it.id;
      QObject::connect(act, &QAction::triggered, menu, [&e, item_id]() {
        dispatch_quick_event(e, NV_CONTEXT_MENU_EVENT_ACTION, item_id);
      });
    } else if (it.kind == nv::context_menu::kElementSubmenu) {
      if (it.is_display_inline()) {
        if (!it.title.empty()) menu->addSection(nv::qt::scene_string(it.title));
        fill_quick_qmenu(e, menu, it.children);
      } else {
        QMenu* sub = menu->addMenu(nv::qt::scene_string(it.title));
        fill_quick_qmenu(e, sub, it.children);
      }
    }
  }
}

class NvQuickContextMenuItem final : public QQuickItem {
 public:
  explicit NvQuickContextMenuItem(QuickContextMenuEntry* entry, QQuickItem* parent = nullptr)
      : QQuickItem(parent), entry_(entry) {
    setAcceptedMouseButtons(Qt::RightButton);
  }

  void detach() noexcept { entry_ = nullptr; }

 protected:
  void mousePressEvent(QMouseEvent* event) override {
    if (entry_ != nullptr && event->button() == Qt::RightButton && !entry_->state.effective_disabled() &&
        !entry_->state.spec.items.empty()) {
      dispatch_quick_event(*entry_, NV_CONTEXT_MENU_EVENT_WILL_OPEN);
      auto* menu = new QMenu();
      menu->setAttribute(Qt::WA_DeleteOnClose);
      if (!entry_->state.spec.title.empty()) menu->addSection(nv::qt::scene_string(entry_->state.spec.title));
      fill_quick_qmenu(*entry_, menu, entry_->state.spec.items);
      QuickContextMenuEntry* ep = entry_;
      QObject::connect(menu, &QMenu::aboutToHide, this, [ep]() {
        if (ep == nullptr) return;
        dispatch_quick_event(*ep, NV_CONTEXT_MENU_EVENT_WILL_CLOSE);
        dispatch_quick_event(*ep, NV_CONTEXT_MENU_EVENT_DID_CLOSE);
      });
      menu->popup(event->globalPosition().toPoint());
      dispatch_quick_event(*entry_, NV_CONTEXT_MENU_EVENT_DID_OPEN);
      event->accept();
      return;
    }
    QQuickItem::mousePressEvent(event);
  }

 private:
  QuickContextMenuEntry* entry_ = nullptr;
};

class QtQuickContextMenuComponent final : public QtQuickNativeViewComponent {
 public:
  ~QtQuickContextMenuComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_CONTEXT_MENU_KEY; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables&, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, bool full) override {
    cache_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources, full);
  }

  void mount_batch(QtQuickSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QQuickItem*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto entry = std::make_unique<QuickContextMenuEntry>();
      entry->host = ctx.host;
      entry->id = it.id;
      auto* qitem = new NvQuickContextMenuItem(entry.get());
      entry->item = qitem;
      *it.handle = qitem;
      entries_[it.id] = std::move(entry);
    }
  }

  void sync_batch(QtQuickSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<QQuickItem*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) {
      cache_.erase(id);
      if (auto it = entries_.find(id); it != entries_.end()) {
        if (auto* qi = dynamic_cast<NvQuickContextMenuItem*>(it->second->item.data())) qi->detach();
        entries_.erase(it);
      }
    }
    for (const auto& it : items) {
      const auto eit = entries_.find(it.id);
      if (eit == entries_.end() || !eit->second) continue;
      eit->second->host = ctx.host;
      (void)nv::context_menu::resolve_state(scene, tables, table, it.index, cache_.find(it.id), eit->second->state);
    }
  }

  void unmount_batch(QtQuickSyncContext&, std::span<host::UnmountItem<QQuickItem*>> items) override {
    for (const auto& it : items) {
      cache_.erase(it.id);
      if (auto eit = entries_.find(it.id); eit != entries_.end()) {
        if (auto* qi = dynamic_cast<NvQuickContextMenuItem*>(eit->second->item.data())) qi->detach();
        entries_.erase(eit);
      }
    }
  }

  void clear() noexcept override {
    cache_.clear();
    for (auto& [_, e] : entries_) {
      if (auto* qi = dynamic_cast<NvQuickContextMenuItem*>(e->item.data())) qi->detach();
    }
    entries_.clear();
  }

 private:
  nv::context_menu::ContextMenuCache cache_;
  std::unordered_map<uint32_t, std::unique_ptr<QuickContextMenuEntry>> entries_;
};

}  // namespace

std::unique_ptr<QtQuickNativeViewComponent> make_quick_context_menu_component() {
  return std::make_unique<QtQuickContextMenuComponent>();
}

}  // namespace nv::context_menu_qt
