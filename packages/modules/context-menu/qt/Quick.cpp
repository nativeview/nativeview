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
#include <unordered_set>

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
  QPointer<QMenu> active_menu;
  ContextMenuResolvedState state;
};

void dispatch_quick_event(QuickContextMenuEntry& e, uint32_t event_id, uint32_t w0 = 0u) {
  if (e.host == nullptr) return;
  const std::array<uint32_t, 6> words{w0, 0u, 0u, 0u, 0u, 0u};
  (void)e.host->dispatch_table_event(NV_TABLE_CONTEXT_MENU_KEY, e.id, event_id, words);
}

void teardown_quick_entry(const std::shared_ptr<QuickContextMenuEntry>& e) noexcept {
  if (!e) return;
  e->host = nullptr;
  if (!e->active_menu.isNull()) {
    QMenu* menu = e->active_menu.data();
    e->active_menu.clear();
    menu->disconnect();
    menu->close();
  }
}

void fill_quick_qmenu(const std::shared_ptr<QuickContextMenuEntry>& entry, QMenu* menu,
                      const std::vector<MenuItem>& items, bool emit_deferred, size_t depth,
                      std::unordered_set<uint32_t>& visited) {
  if (!entry || depth > nv::context_menu::kMaxDepth) return;
  const std::weak_ptr<QuickContextMenuEntry> weak = entry;
  for (const auto& it : items) {
    if (it.kind == nv::context_menu::kElementSeparator) {
      menu->addSeparator();
    } else if (it.kind == nv::context_menu::kElementDeferred) {
      if (visited.contains(it.id)) continue;
      if (const auto* resolved = entry->state.deferred.find(it.id)) {
        visited.insert(it.id);
        fill_quick_qmenu(entry, menu, *resolved, false, depth + 1u, visited);
        visited.erase(it.id);
      } else {
        QAction* loading = menu->addAction(QStringLiteral("Loading\u2026"));
        loading->setEnabled(false);
        if (emit_deferred) dispatch_quick_event(*entry, NV_CONTEXT_MENU_EVENT_DEFERRED_REQUEST, it.id);
      }
    } else if (it.kind == nv::context_menu::kElementAction) {
      if (it.is_hidden()) continue;
      QString title = nv::qt::scene_string(it.title);
      if (it.state == MenuItemState::Mixed) title = QStringLiteral("\u2212 ") + title;
      QAction* act = menu->addAction(title);
      act->setEnabled(!it.is_disabled());
      if (it.state == MenuItemState::On) {
        act->setCheckable(true);
        act->setChecked(true);
      }
      const uint32_t item_id = it.id;
      QObject::connect(act, &QAction::triggered, menu, [weak, item_id]() {
        if (const auto locked = weak.lock()) {
          if (!locked->state.effective_disabled()) {
            dispatch_quick_event(*locked, NV_CONTEXT_MENU_EVENT_ACTION, item_id);
          }
        }
      });
    } else if (it.kind == nv::context_menu::kElementSubmenu) {
      if (it.is_display_inline()) {
        if (!it.title.empty()) menu->addSection(nv::qt::scene_string(it.title));
        fill_quick_qmenu(entry, menu, it.children, emit_deferred, depth + 1u, visited);
      } else {
        QMenu* sub = menu->addMenu(nv::qt::scene_string(it.title));
        fill_quick_qmenu(entry, sub, it.children, emit_deferred, depth + 1u, visited);
      }
    }
  }
}

class NvQuickContextMenuItem final : public QQuickItem {
 public:
  explicit NvQuickContextMenuItem(std::weak_ptr<QuickContextMenuEntry> entry, QQuickItem* parent = nullptr)
      : QQuickItem(parent), entry_(std::move(entry)) {
    setAcceptedMouseButtons(Qt::RightButton);
  }

  void detach() noexcept { entry_.reset(); }

 protected:
  void mousePressEvent(QMouseEvent* event) override {
    const auto ep = entry_.lock();
    if (ep && event->button() == Qt::RightButton && !ep->state.effective_disabled() &&
        !ep->state.spec.items.empty()) {
      if (!ep->active_menu.isNull()) {
        ep->active_menu->disconnect();
        ep->active_menu->close();
        ep->active_menu.clear();
      }
      dispatch_quick_event(*ep, NV_CONTEXT_MENU_EVENT_WILL_OPEN);
      auto* menu = new QMenu();
      menu->setAttribute(Qt::WA_DeleteOnClose);
      if (!ep->state.spec.title.empty()) menu->addSection(nv::qt::scene_string(ep->state.spec.title));
      std::unordered_set<uint32_t> visited;
      fill_quick_qmenu(ep, menu, ep->state.spec.items, true, 0u, visited);
      ep->active_menu = menu;
      const std::weak_ptr<QuickContextMenuEntry> weak = ep;
      QObject::connect(menu, &QMenu::aboutToHide, menu, [weak]() {
        if (const auto locked = weak.lock()) {
          locked->active_menu.clear();
          dispatch_quick_event(*locked, NV_CONTEXT_MENU_EVENT_WILL_CLOSE);
          dispatch_quick_event(*locked, NV_CONTEXT_MENU_EVENT_DID_CLOSE);
        }
      });
      menu->popup(event->globalPosition().toPoint());
      dispatch_quick_event(*ep, NV_CONTEXT_MENU_EVENT_DID_OPEN);
      event->accept();
      return;
    }
    QQuickItem::mousePressEvent(event);
  }

 private:
  std::weak_ptr<QuickContextMenuEntry> entry_;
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
      auto entry = std::make_shared<QuickContextMenuEntry>();
      entry->host = ctx.host;
      entry->id = it.id;
      auto* qitem = new NvQuickContextMenuItem(entry);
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
        teardown_quick_entry(it->second);
        entries_.erase(it);
      }
    }
    ContextMenuResolvedState next;
    for (const auto& it : items) {
      const auto eit = entries_.find(it.id);
      if (eit == entries_.end() || !eit->second) continue;
      const auto& entry = eit->second;
      entry->host = ctx.host;
      if (!nv::context_menu::resolve_state(scene, tables, table, it.index, cache_.find(it.id), next)) continue;
      const bool def_changed = !(entry->state.deferred == next.deferred);
      entry->state = std::move(next);
      if (!entry->active_menu.isNull()) {
        if (entry->state.effective_disabled()) {
          entry->active_menu->close();
        } else if (def_changed) {
          entry->active_menu->clear();
          if (!entry->state.spec.title.empty()) {
            entry->active_menu->addSection(nv::qt::scene_string(entry->state.spec.title));
          }
          std::unordered_set<uint32_t> visited;
          fill_quick_qmenu(entry, entry->active_menu.data(), entry->state.spec.items, false, 0u, visited);
        }
      }
    }
  }

  void unmount_batch(QtQuickSyncContext&, std::span<host::UnmountItem<QQuickItem*>> items) override {
    for (const auto& it : items) {
      cache_.erase(it.id);
      if (auto eit = entries_.find(it.id); eit != entries_.end()) {
        if (auto* qi = dynamic_cast<NvQuickContextMenuItem*>(eit->second->item.data())) qi->detach();
        teardown_quick_entry(eit->second);
        entries_.erase(eit);
      }
    }
  }

  void clear() noexcept override {
    cache_.clear();
    for (auto& [_, e] : entries_) {
      if (auto* qi = dynamic_cast<NvQuickContextMenuItem*>(e->item.data())) qi->detach();
      teardown_quick_entry(e);
    }
    entries_.clear();
  }

 private:
  nv::context_menu::ContextMenuCache cache_;
  std::unordered_map<uint32_t, std::shared_ptr<QuickContextMenuEntry>> entries_;
};

}  // namespace

std::unique_ptr<QtQuickNativeViewComponent> make_quick_context_menu_component() {
  return std::make_unique<QtQuickContextMenuComponent>();
}

}  // namespace nv::context_menu_qt
