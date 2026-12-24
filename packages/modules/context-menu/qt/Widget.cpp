// `nv.context_menu` Qt Widgets `NativeViewComponent` plugin (`QMenu` on child-hosting container,
// floating `QWidget` tool popups for `MenuAccessory`, and `dismiss_revision` support).
#include <nv/context_menu/qt/component.hpp>

#include <nv/context_menu/accessory_layout.hpp>
#include <nv/context_menu/nv_context_menu_tables.generated.h>
#include <nv/context_menu/state.hpp>

#include "Events.hpp"
#include "Helpers.hpp"
#include "Scrub.hpp"
#include <nv/qt/widget.hpp>
#include <nv/qt_component_helpers.hpp>

#include <QAction>
#include <QGraphicsEffect>
#include <QGuiApplication>
#include <QIcon>
#include <QMenu>
#include <QMetaObject>
#include <QPointer>
#include <QScreen>
#include <QWidget>

#include <algorithm>
#include <cmath>
#include <memory>
#include <unordered_map>
#include <unordered_set>
#include <vector>

namespace nv::context_menu_qt {

namespace {

using nv::context_menu::AccessoryRect;
using nv::context_menu::AccessorySize;
using nv::context_menu::ContextMenuResolvedState;
using nv::context_menu::MenuAccessory;
using nv::context_menu::MenuItem;
using nv::context_menu::MenuItemState;
using nv::qt::QtHost;
using nv::qt::QtWidgetNativeViewComponent;
using nv::qt::QtWidgetSyncContext;

struct MountedAccessory {
  QPointer<QWidget> popup;
  QPointer<QWidget> widget;
  QPointer<QWidget> orig_parent;
  QRect orig_geom;
  QPointer<QGraphicsEffect> effect;
  bool orig_visible = true;
  bool orig_transparent = false;
  bool orig_effect_enabled = true;
};

struct ContextMenuEntry {
  QtHost* host = nullptr;
  uint32_t id = 0u;
  QPointer<QWidget> root_widget;
  QPointer<QWidget> container;
  QPointer<QMenu> active_menu;
  QMetaObject::Connection ctx_conn;
  bool synced = false;
  ContextMenuResolvedState state;
  std::vector<MountedAccessory> active_accessories;
};

void dismiss_widget_accessories(ContextMenuEntry& e) noexcept {
  for (auto rit = e.active_accessories.rbegin(); rit != e.active_accessories.rend(); ++rit) {
    MountedAccessory& m = *rit;
    if (!m.widget.isNull()) {
      QWidget* w = m.widget.data();
      w->setAttribute(Qt::WA_TransparentForMouseEvents, m.orig_transparent);
      if (!m.effect.isNull()) m.effect->setEnabled(m.orig_effect_enabled);
      if (!m.orig_parent.isNull()) {
        w->setParent(m.orig_parent.data());
        w->setGeometry(m.orig_geom);
        w->setVisible(m.orig_visible);
      } else {
        w->setParent(nullptr);
      }
    }
    if (!m.popup.isNull()) {
      m.popup->hide();
      m.popup->deleteLater();
    }
  }
  e.active_accessories.clear();
}

void present_widget_accessories(ContextMenuEntry& e, QWidget* anchor, QMenu* menu, const QPoint& global_pos) {
  dismiss_widget_accessories(e);
  if (anchor == nullptr || e.state.spec.accessories.empty()) return;
  auto* nv_root = qobject_cast<nv::qt::NvQtWidget*>(e.root_widget.data());
  if (nv_root == nullptr) return;

  std::vector<MenuAccessory> valid;
  std::vector<QWidget*> widgets;
  std::vector<AccessorySize> sizes;
  std::unordered_set<QWidget*> seen;
  for (const auto& acc : e.state.spec.accessories) {
    QWidget* w = nv_root->nativeWidgetForNodeId(acc.node_id);
    if (w == nullptr || w == anchor || w->isAncestorOf(anchor) || !seen.insert(w).second) continue;
    QSize sz = w->size();
    if (sz.width() <= 0 || sz.height() <= 0) sz = w->sizeHint();
    valid.push_back(acc);
    widgets.push_back(w);
    sizes.push_back(AccessorySize{static_cast<float>(sz.width()), static_cast<float>(sz.height())});
  }
  if (valid.empty()) return;

  const QPoint anchor_global = anchor->mapToGlobal(QPoint(0, 0));
  const AccessoryRect preview_rect{static_cast<float>(anchor_global.x()), static_cast<float>(anchor_global.y()),
                                   static_cast<float>(std::max(1, anchor->width())),
                                   static_cast<float>(std::max(1, anchor->height()))};
  const QSize menu_sz = (menu != nullptr) ? menu->sizeHint() : QSize();
  const float menu_w =
      menu_sz.width() > 0 ? static_cast<float>(menu_sz.width()) : nv::context_menu::policy_min_width_px();
  const float menu_h = menu_sz.height() > 0
                           ? static_cast<float>(menu_sz.height())
                           : nv::context_menu::estimate_menu_height_px(e.state.spec.items, e.state.spec.title);
  const AccessoryRect menu_rect{static_cast<float>(global_pos.x()), static_cast<float>(global_pos.y()), menu_w, menu_h};

  AccessoryRect viewport{};
  QScreen* screen = QGuiApplication::screenAt(global_pos);
  if (screen == nullptr) screen = QGuiApplication::primaryScreen();
  if (screen != nullptr) {
    const QRect avail = screen->availableGeometry();
    viewport = AccessoryRect{static_cast<float>(avail.x()), static_cast<float>(avail.y()),
                             static_cast<float>(avail.width()), static_cast<float>(avail.height())};
  }

  const auto rects = nv::context_menu::compute_accessory_rects(
      valid, sizes, preview_rect, menu_rect, viewport, nv::context_menu::policy_viewport_margin_px(), e.state.rtl);

  for (size_t i = 0u; i < valid.size(); ++i) {
    const auto& acc = valid[i];
    QWidget* w = widgets[i];
    const auto& r = rects[i];

    MountedAccessory m{};
    m.widget = w;
    m.orig_parent = w->parentWidget();
    m.orig_geom = w->geometry();
    m.orig_visible = w->isVisible();
    m.orig_transparent = w->testAttribute(Qt::WA_TransparentForMouseEvents);
    m.effect = w->graphicsEffect();
    m.orig_effect_enabled = !m.effect.isNull() ? m.effect->isEnabled() : true;

    auto* popup = new QWidget(anchor, Qt::Tool | Qt::FramelessWindowHint | Qt::WindowStaysOnTopHint |
                                          Qt::WindowDoesNotAcceptFocus);
    popup->setAttribute(Qt::WA_ShowWithoutActivating, true);
    popup->setAttribute(Qt::WA_TranslucentBackground, true);
    popup->setAttribute(Qt::WA_TransparentForMouseEvents, !acc.interactive);

    const int pw = std::max(1, static_cast<int>(std::lround(r.width)));
    const int ph = std::max(1, static_cast<int>(std::lround(r.height)));
    w->setParent(popup);
    w->setAttribute(Qt::WA_TransparentForMouseEvents, !acc.interactive);
    if (!m.effect.isNull()) m.effect->setEnabled(false);
    w->setGeometry(0, 0, pw, ph);
    w->show();

    const AccessoryRect& target_rect =
        (acc.location == nv::context_menu::AccessoryLocation::Preview && !preview_rect.empty()) ? preview_rect
                                                                                                : menu_rect;
    const auto resolved_edge = nv::context_menu::resolve_accessory_edge(
        acc.edge, target_rect, viewport, nv::context_menu::policy_viewport_margin_px());
    show_accessory_popup_animated(popup, acc, r, resolved_edge, e.state.rtl);
    m.popup = popup;
    e.active_accessories.push_back(std::move(m));
  }
}

/// The node of the interactive accessory widget under global point `at` (0: none).
uint32_t accessory_node_at(const ContextMenuEntry& e, QPoint at) {
  auto* root = qobject_cast<nv::qt::NvQtWidget*>(e.root_widget.data());
  if (root == nullptr) return 0u;
  for (auto it = e.active_accessories.rbegin(); it != e.active_accessories.rend(); ++it) {
    QWidget* popup = it->popup.data();
    if (popup == nullptr || popup->testAttribute(Qt::WA_TransparentForMouseEvents) || !popup->geometry().contains(at)) {
      continue;
    }
    for (QWidget* w = popup->childAt(popup->mapFromGlobal(at)); w != nullptr && w != popup; w = w->parentWidget()) {
      if (const uint32_t node = root->nodeIdForNativeWidget(w); node != 0u) return node;
    }
  }
  return 0u;
}

void teardown_widget_entry(const std::shared_ptr<ContextMenuEntry>& e) noexcept {
  if (!e) return;
  e->host = nullptr;
  QObject::disconnect(e->ctx_conn);
  dismiss_widget_accessories(*e);
  if (!e->active_menu.isNull()) {
    QMenu* menu = e->active_menu.data();
    e->active_menu.clear();
    menu->disconnect();
    menu->close();
  }
}

void populate_qmenu(const std::shared_ptr<ContextMenuEntry>& entry, QMenu* menu, const std::vector<MenuItem>& items,
                    bool emit_deferred, size_t depth, std::unordered_set<uint32_t>& visited) {
  if (!entry || depth > nv::context_menu::kMaxDepth) return;
  const std::weak_ptr<ContextMenuEntry> weak = entry;
  for (const auto& it : items) {
    if (it.kind == nv::context_menu::kElementSeparator) {
      menu->addSeparator();
    } else if (it.kind == nv::context_menu::kElementDeferred) {
      if (visited.contains(it.id)) continue;
      const auto* resolved = entry->state.deferred.find(it.id);
      if (resolved != nullptr) {
        visited.insert(it.id);
        populate_qmenu(entry, menu, *resolved, false, depth + 1u, visited);
        visited.erase(it.id);
      } else {
        QAction* loading = menu->addAction(QStringLiteral("Loading\u2026"));
        loading->setEnabled(false);
        if (emit_deferred) dispatch_menu_event(*entry, NV_CONTEXT_MENU_EVENT_DEFERRED_REQUEST, it.id);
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
        const QIcon ic = resolve_tinted_menu_icon(it.icon, it.icon_color, it.is_destructive());
        if (!ic.isNull()) act->setIcon(ic);
      }
      if (it.is_destructive()) act->setProperty("nvDestructive", true);
      const uint32_t item_id = it.id;
      QObject::connect(act, &QAction::triggered, menu, [weak, item_id]() {
        if (const auto locked = weak.lock()) {
          if (!locked->state.effective_disabled()) {
            dispatch_menu_event(*locked, NV_CONTEXT_MENU_EVENT_ACTION, item_id);
          }
        }
      });
    } else if (it.kind == nv::context_menu::kElementSubmenu) {
      if (it.is_display_inline()) {
        if (!it.title.empty()) menu->addSection(nv::qt::scene_string(it.title));
        else menu->addSeparator();
        populate_qmenu(entry, menu, it.children, emit_deferred, depth + 1u, visited);
        menu->addSeparator();
      } else {
        QMenu* sub = menu->addMenu(nv::qt::scene_string(it.title));
        if (!it.icon.empty()) {
          const QIcon ic = resolve_tinted_menu_icon(it.icon, it.icon_color, it.is_destructive());
          if (!ic.isNull()) sub->setIcon(ic);
        }
        populate_qmenu(entry, sub, it.children, emit_deferred, depth + 1u, visited);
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
      auto entry = std::make_shared<ContextMenuEntry>();
      entry->host = ctx.host;
      entry->root_widget = ctx.root_widget;
      entry->id = it.id;
      auto* widget = new QWidget(nullptr);
      widget->setContextMenuPolicy(Qt::CustomContextMenu);
      entry->container = widget;
      const std::weak_ptr<ContextMenuEntry> weak = entry;
      const QPointer<QWidget> safe_widget = widget;
      entry->ctx_conn = QObject::connect(
          widget, &QWidget::customContextMenuRequested, widget, [weak, safe_widget](const QPoint& pos) {
            const auto ep = weak.lock();
            if (!ep || safe_widget.isNull() || ep->state.effective_disabled() || ep->state.spec.items.empty()) return;
            dismiss_widget_accessories(*ep);
            if (!ep->active_menu.isNull()) {
              ep->active_menu->disconnect();
              ep->active_menu->close();
              ep->active_menu.clear();
            }
            dispatch_menu_event(*ep, NV_CONTEXT_MENU_EVENT_WILL_OPEN);
            auto* menu = new QMenu(safe_widget.data());
            menu->setAttribute(Qt::WA_DeleteOnClose);
            if (!ep->state.spec.title.empty()) menu->addSection(nv::qt::scene_string(ep->state.spec.title));
            std::unordered_set<uint32_t> visited;
            // A copy: the app may answer a deferred request synchronously, replacing the spec being read.
            const std::vector<MenuItem> items = ep->state.spec.items;
            populate_qmenu(ep, menu, items, true, 0u, visited);
            ep->active_menu = menu;
            QObject::connect(menu, &QMenu::aboutToHide, safe_widget.data(), [weak]() {
              if (const auto locked = weak.lock()) {
                locked->active_menu.clear();
                dismiss_widget_accessories(*locked);
                dispatch_menu_event(*locked, NV_CONTEXT_MENU_EVENT_WILL_CLOSE);
                dispatch_menu_event(*locked, NV_CONTEXT_MENU_EVENT_DID_CLOSE);
              }
            });
            const QPoint global_pos = safe_widget->mapToGlobal(pos);
            menu->popup(global_pos);
            present_widget_accessories(*ep, safe_widget.data(), menu, global_pos);
            new MenuScrub(
                menu, [weak] { const auto locked = weak.lock(); return locked ? locked->host : nullptr; },
                [weak](QPoint at) { const auto locked = weak.lock(); return locked ? accessory_node_at(*locked, at) : 0u; });
            dispatch_menu_event(*ep, NV_CONTEXT_MENU_EVENT_DID_OPEN);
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
      if (const auto eit = entries_.find(id); eit != entries_.end()) {
        teardown_widget_entry(eit->second);
        entries_.erase(eit);
      }
    }
    ContextMenuResolvedState next;
    for (const auto& it : items) {
      const auto eit = entries_.find(it.id);
      if (eit == entries_.end() || !eit->second) continue;
      const auto& entry = eit->second;
      entry->host = ctx.host;
      entry->root_widget = ctx.root_widget;
      if (!nv::context_menu::resolve_state(scene, tables, table, it.index, cache_.find(it.id), next)) continue;
      const bool def_changed = !(entry->state.deferred == next.deferred);
      const bool dismiss_bumped = entry->synced && entry->state.dismiss_revision != next.dismiss_revision;
      entry->state = std::move(next);
      entry->synced = true;
      if (!entry->active_menu.isNull()) {
        if (entry->state.effective_disabled() || dismiss_bumped) {
          dismiss_widget_accessories(*entry);
          entry->active_menu->close();
        } else if (def_changed) {
          entry->active_menu->clear();
          if (!entry->state.spec.title.empty()) {
            entry->active_menu->addSection(nv::qt::scene_string(entry->state.spec.title));
          }
          std::unordered_set<uint32_t> visited;
          populate_qmenu(entry, entry->active_menu.data(), entry->state.spec.items, false, 0u, visited);
        }
      }
    }
  }

  void unmount_batch(QtWidgetSyncContext&, std::span<host::UnmountItem<QWidget*>> items) override {
    for (const auto& it : items) {
      cache_.erase(it.id);
      if (const auto eit = entries_.find(it.id); eit != entries_.end()) {
        teardown_widget_entry(eit->second);
        entries_.erase(eit);
      }
    }
  }

  void clear() noexcept override {
    cache_.clear();
    for (auto& [_, e] : entries_) teardown_widget_entry(e);
    entries_.clear();
  }

 private:
  nv::context_menu::ContextMenuCache cache_;
  std::unordered_map<uint32_t, std::shared_ptr<ContextMenuEntry>> entries_;
};

}  // namespace

std::unique_ptr<QtWidgetNativeViewComponent> make_widget_context_menu_component() {
  return std::make_unique<QtWidgetContextMenuComponent>();
}

#if !defined(NV_QT_HAS_QUICK)
std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_context_menu_component() { return nullptr; }
#endif

}  // namespace nv::context_menu_qt
