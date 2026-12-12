// `nv.context_menu` Qt Widgets `NativeViewComponent` plugin (`QMenu` on child-hosting container).
#include <nv/context_menu/qt/component.hpp>

#include <nv/context_menu/nv_context_menu_tables.generated.h>
#include <nv/context_menu/state.hpp>
#include <nv/qt_component_helpers.hpp>

#include <QAction>
#include <QIcon>
#include <QMenu>
#include <QPointer>
#include <QWidget>

#include <array>
#include <memory>
#include <unordered_map>
#include <vector>

namespace nv::context_menu_qt {

namespace {

using nv::context_menu::ContextMenuResolvedState;
using nv::context_menu::MenuItem;
using nv::context_menu::MenuItemState;
using nv::qt::QtHost;
using nv::qt::QtWidgetNativeViewComponent;
using nv::qt::QtWidgetSyncContext;

struct ContextMenuEntry {
  QtHost* host = nullptr;
  uint32_t id = 0u;
  QPointer<QWidget> container;
  QPointer<QMenu> active_menu;
  ContextMenuResolvedState state;
};

void dispatch_qt_event(ContextMenuEntry& e, uint32_t event_id, uint32_t w0 = 0u) {
  if (e.host == nullptr) return;
  const std::array<uint32_t, 6> words{w0, 0u, 0u, 0u, 0u, 0u};
  (void)e.host->dispatch_table_event(NV_TABLE_CONTEXT_MENU_KEY, e.id, event_id, words);
}

void populate_qmenu(ContextMenuEntry& e, QMenu* menu, const std::vector<MenuItem>& items, bool emit_deferred) {
  for (const auto& it : items) {
    if (it.kind == nv::context_menu::kElementSeparator) {
      menu->addSeparator();
    } else if (it.kind == nv::context_menu::kElementDeferred) {
      const auto* resolved = e.state.deferred.find(it.id);
      if (resolved != nullptr) {
        populate_qmenu(e, menu, *resolved, false);
      } else {
        QAction* loading = menu->addAction(QStringLiteral("Loading\u2026"));
        loading->setEnabled(false);
        if (emit_deferred) dispatch_qt_event(e, NV_CONTEXT_MENU_EVENT_DEFERRED_REQUEST, it.id);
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
      if (!it.subtitle.empty()) act->setToolTip(nv::qt::scene_string(it.subtitle));
      if (!it.icon.empty()) {
        const QIcon ic = QIcon::fromTheme(nv::qt::scene_string(it.icon));
        if (!ic.isNull()) act->setIcon(ic);
      }
      if (it.is_destructive()) act->setProperty("nvDestructive", true);
      const uint32_t item_id = it.id;
      QObject::connect(act, &QAction::triggered, menu, [&e, item_id]() {
        dispatch_qt_event(e, NV_CONTEXT_MENU_EVENT_ACTION, item_id);
      });
    } else if (it.kind == nv::context_menu::kElementSubmenu) {
      if (it.is_display_inline()) {
        if (!it.title.empty()) menu->addSection(nv::qt::scene_string(it.title));
        else menu->addSeparator();
        populate_qmenu(e, menu, it.children, emit_deferred);
        menu->addSeparator();
      } else {
        QMenu* sub = menu->addMenu(nv::qt::scene_string(it.title));
        if (!it.icon.empty()) {
          const QIcon ic = QIcon::fromTheme(nv::qt::scene_string(it.icon));
          if (!ic.isNull()) sub->setIcon(ic);
        }
        populate_qmenu(e, sub, it.children, emit_deferred);
      }
    }
  }
}

class QtWidgetContextMenuComponent final : public QtWidgetNativeViewComponent {
 public:
  ~QtWidgetContextMenuComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_CONTEXT_MENU_KEY; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables&, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, bool full) override {
    cache_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources, full);
  }

  void mount_batch(QtWidgetSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QWidget*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto entry = std::make_unique<ContextMenuEntry>();
      entry->host = ctx.host;
      entry->id = it.id;
      auto* widget = new QWidget(nullptr);
      widget->setContextMenuPolicy(Qt::CustomContextMenu);
      entry->container = widget;
      ContextMenuEntry* ep = entry.get();
      QObject::connect(widget, &QWidget::customContextMenuRequested, widget, [ep, widget](const QPoint& pos) {
        if (ep == nullptr || ep->state.effective_disabled() || ep->state.spec.items.empty()) return;
        dispatch_qt_event(*ep, NV_CONTEXT_MENU_EVENT_WILL_OPEN);
        auto* menu = new QMenu(widget);
        menu->setAttribute(Qt::WA_DeleteOnClose);
        if (!ep->state.spec.title.empty()) menu->addSection(nv::qt::scene_string(ep->state.spec.title));
        populate_qmenu(*ep, menu, ep->state.spec.items, true);
        ep->active_menu = menu;
        QObject::connect(menu, &QMenu::aboutToHide, widget, [ep]() {
          if (ep == nullptr) return;
          dispatch_qt_event(*ep, NV_CONTEXT_MENU_EVENT_WILL_CLOSE);
          dispatch_qt_event(*ep, NV_CONTEXT_MENU_EVENT_DID_CLOSE);
        });
        menu->popup(widget->mapToGlobal(pos));
        dispatch_qt_event(*ep, NV_CONTEXT_MENU_EVENT_DID_OPEN);
      });
      *it.handle = widget;
      entries_[it.id] = std::move(entry);
    }
  }

  void sync_batch(QtWidgetSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<QWidget*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) {
      cache_.erase(id);
      entries_.erase(id);
    }
    ContextMenuResolvedState next;
    for (const auto& it : items) {
      const auto eit = entries_.find(it.id);
      if (eit == entries_.end() || !eit->second) continue;
      ContextMenuEntry& e = *eit->second;
      e.host = ctx.host;
      if (!nv::context_menu::resolve_state(scene, tables, table, it.index, cache_.find(it.id), next)) continue;
      const bool def_changed = !(e.state.deferred == next.deferred);
      e.state = std::move(next);
      if (def_changed && !e.active_menu.isNull()) {
        e.active_menu->clear();
        if (!e.state.spec.title.empty()) e.active_menu->addSection(nv::qt::scene_string(e.state.spec.title));
        populate_qmenu(e, e.active_menu.data(), e.state.spec.items, false);
      }
    }
  }

  void unmount_batch(QtWidgetSyncContext&, std::span<host::UnmountItem<QWidget*>> items) override {
    for (const auto& it : items) {
      cache_.erase(it.id);
      entries_.erase(it.id);
    }
  }

  void clear() noexcept override {
    cache_.clear();
    entries_.clear();
  }

 private:
  nv::context_menu::ContextMenuCache cache_;
  std::unordered_map<uint32_t, std::unique_ptr<ContextMenuEntry>> entries_;
};

}  // namespace

std::unique_ptr<QtWidgetNativeViewComponent> make_widget_context_menu_component() {
  return std::make_unique<QtWidgetContextMenuComponent>();
}

#if !defined(NV_QT_HAS_QUICK)
std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_context_menu_component() { return nullptr; }
#endif

}  // namespace nv::context_menu_qt
