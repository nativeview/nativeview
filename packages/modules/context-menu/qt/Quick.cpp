// `nv.context_menu` Qt Quick `NativeViewComponent` plugin (child-hosting `QQuickItem` + `QMenu` +
// `dismiss_revision` + accessory popup support).
#include <nv/context_menu/qt/component.hpp>

#include <nv/context_menu/accessory_layout.hpp>
#include <nv/context_menu/nv_context_menu_tables.generated.h>
#include <nv/context_menu/state.hpp>

#include "Events.hpp"
#include "Helpers.hpp"
#include "Scrub.hpp"
#include <nv/qt/quick_item.hpp>

#include <QContextMenuEvent>
#include <QGuiApplication>
#include <QLabel>
#include <QMenu>
#include <QMouseEvent>
#include <QPointer>
#include <QQuickItem>
#include <QQuickWindow>
#include <QScreen>
#include <QVBoxLayout>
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
using nv::context_menu::MenuItem;
using nv::context_menu::MenuItemState;
using nv::qt::QtHost;
using nv::qt::QtQuickNativeViewComponent;
using nv::qt::QtQuickSyncContext;

struct QuickContextMenuEntry {
  QtHost* host = nullptr;
  uint32_t id = 0u;
  QPointer<QQuickItem> root_item;
  QPointer<QQuickItem> item;
  QPointer<QMenu> active_menu;
  bool synced = false;
  ContextMenuResolvedState state;
  std::vector<QPointer<QWidget>> active_accessories;
};

class QuickAccessoryPopup final : public QWidget {
 public:
  QuickAccessoryPopup(std::weak_ptr<QuickContextMenuEntry> entry, uint32_t acc_node_id, bool interactive,
                      const QString& text)
      : QWidget(nullptr, Qt::Tool | Qt::FramelessWindowHint | Qt::WindowStaysOnTopHint |
                             Qt::WindowDoesNotAcceptFocus),
        entry_(std::move(entry)),
        acc_node_id_(acc_node_id),
        interactive_(interactive) {
    setAttribute(Qt::WA_ShowWithoutActivating, true);
    setAttribute(Qt::WA_TransparentForMouseEvents, !interactive_);
    auto* lay = new QVBoxLayout(this);
    lay->setContentsMargins(8, 4, 8, 4);
    auto* lbl = new QLabel(text, this);
    lbl->setAlignment(Qt::AlignCenter);
    lay->addWidget(lbl);
  }

  /// The node a press here activates (0: not interactive).
  [[nodiscard]] uint32_t press_node() const noexcept { return interactive_ ? acc_node_id_ : 0u; }

 protected:
  void mouseReleaseEvent(QMouseEvent* ev) override {
    if (interactive_ && ev->button() == Qt::LeftButton) {
      if (const auto locked = entry_.lock()) {
        if (locked->host != nullptr) {
          (void)locked->host->simulate_press(acc_node_id_, static_cast<float>(ev->position().x()),
                                             static_cast<float>(ev->position().y()));
        }
      }
      ev->accept();
      return;
    }
    QWidget::mouseReleaseEvent(ev);
  }

 private:
  std::weak_ptr<QuickContextMenuEntry> entry_;
  uint32_t acc_node_id_ = 0u;
  bool interactive_ = true;
};

void dismiss_quick_accessories(QuickContextMenuEntry& e) noexcept {
  for (auto& pop : e.active_accessories) {
    if (!pop.isNull()) {
      pop->hide();
      pop->deleteLater();
    }
  }
  e.active_accessories.clear();
}

uint32_t accessory_node_at(const QuickContextMenuEntry& e, QPoint at) {
  for (auto it = e.active_accessories.rbegin(); it != e.active_accessories.rend(); ++it) {
    const auto* popup = dynamic_cast<const QuickAccessoryPopup*>(it->data());
    if (popup != nullptr && popup->geometry().contains(at)) return popup->press_node();
  }
  return 0u;
}

void present_quick_accessories(const std::shared_ptr<QuickContextMenuEntry>& e, QQuickItem* anchor, QMenu* menu,
                               const QPoint& global_pos) {
  if (!e) return;
  dismiss_quick_accessories(*e);
  if (anchor == nullptr || e->state.spec.accessories.empty()) return;
  auto* nv_quick = qobject_cast<nv::qt::NvQtQuickItem*>(e->root_item.data());

  std::vector<AccessorySize> sizes;
  sizes.reserve(e->state.spec.accessories.size());
  for (const auto& acc : e->state.spec.accessories) {
    QRectF nr = nv_quick != nullptr ? nv_quick->nodeRect(acc.node_id) : QRectF();
    sizes.push_back(AccessorySize{static_cast<float>(nr.width()), static_cast<float>(nr.height())});
  }

  const QPointF anchor_global = anchor->mapToGlobal(QPointF(0.0, 0.0));
  const AccessoryRect preview_rect{static_cast<float>(anchor_global.x()), static_cast<float>(anchor_global.y()),
                                   static_cast<float>(std::max(1.0, anchor->width())),
                                   static_cast<float>(std::max(1.0, anchor->height()))};
  const QSize menu_sz = (menu != nullptr) ? menu->sizeHint() : QSize();
  const float menu_w =
      menu_sz.width() > 0 ? static_cast<float>(menu_sz.width()) : nv::context_menu::policy_min_width_px();
  const float menu_h = menu_sz.height() > 0
                           ? static_cast<float>(menu_sz.height())
                           : nv::context_menu::estimate_menu_height_px(e->state.spec.items, e->state.spec.title);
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
      e->state.spec.accessories, sizes, preview_rect, menu_rect, viewport,
      nv::context_menu::policy_viewport_margin_px(), e->state.rtl);

  for (size_t i = 0u; i < e->state.spec.accessories.size(); ++i) {
    const auto& acc = e->state.spec.accessories[i];
    const auto& r = rects[i];
    const QString text = nv_quick != nullptr ? nv_quick->nodeText(acc.node_id) : QString();
    auto* popup = new QuickAccessoryPopup(e, acc.node_id, acc.interactive, text);
    const AccessoryRect& target_rect =
        (acc.location == nv::context_menu::AccessoryLocation::Preview && !preview_rect.empty()) ? preview_rect
                                                                                                : menu_rect;
    const auto resolved_edge = nv::context_menu::resolve_accessory_edge(
        acc.edge, target_rect, viewport, nv::context_menu::policy_viewport_margin_px());
    show_accessory_popup_animated(popup, acc, r, resolved_edge, e->state.rtl);
    e->active_accessories.emplace_back(popup);
  }
}

void teardown_quick_entry(const std::shared_ptr<QuickContextMenuEntry>& e) noexcept {
  if (!e) return;
  e->host = nullptr;
  dismiss_quick_accessories(*e);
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
        fill_quick_qmenu(entry, menu, it.children, emit_deferred, depth + 1u, visited);
      } else {
        QMenu* sub = menu->addMenu(nv::qt::scene_string(it.title));
        if (!it.icon.empty()) {
          const QIcon ic = resolve_tinted_menu_icon(it.icon, it.icon_color, it.is_destructive());
          if (!ic.isNull()) sub->setIcon(ic);
        }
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
      dismiss_quick_accessories(*ep);
      if (!ep->active_menu.isNull()) {
        ep->active_menu->disconnect();
        ep->active_menu->close();
        ep->active_menu.clear();
      }
      dispatch_menu_event(*ep, NV_CONTEXT_MENU_EVENT_WILL_OPEN);
      auto* menu = new QMenu();
      menu->setAttribute(Qt::WA_DeleteOnClose);
      if (!ep->state.spec.title.empty()) menu->addSection(nv::qt::scene_string(ep->state.spec.title));
      std::unordered_set<uint32_t> visited;
      // A copy: the app may answer a deferred request synchronously, replacing the spec being read.
      const std::vector<MenuItem> items = ep->state.spec.items;
      fill_quick_qmenu(ep, menu, items, true, 0u, visited);
      ep->active_menu = menu;
      const std::weak_ptr<QuickContextMenuEntry> weak = ep;
      QObject::connect(menu, &QMenu::aboutToHide, menu, [weak]() {
        if (const auto locked = weak.lock()) {
          locked->active_menu.clear();
          dismiss_quick_accessories(*locked);
          dispatch_menu_event(*locked, NV_CONTEXT_MENU_EVENT_WILL_CLOSE);
          dispatch_menu_event(*locked, NV_CONTEXT_MENU_EVENT_DID_CLOSE);
        }
      });
      const QPoint global_pos = event->globalPosition().toPoint();
      menu->popup(global_pos);
      present_quick_accessories(ep, this, menu, global_pos);
      new MenuScrub(
          menu, [weak] { const auto locked = weak.lock(); return locked ? locked->host : nullptr; },
          [weak](QPoint at) { const auto locked = weak.lock(); return locked ? accessory_node_at(*locked, at) : 0u; });
      dispatch_menu_event(*ep, NV_CONTEXT_MENU_EVENT_DID_OPEN);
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
      entry->root_item = ctx.root_item;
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
      entry->root_item = ctx.root_item;
      if (!nv::context_menu::resolve_state(scene, tables, table, it.index, cache_.find(it.id), next)) continue;
      const bool def_changed = !(entry->state.deferred == next.deferred);
      const bool dismiss_bumped = entry->synced && entry->state.dismiss_revision != next.dismiss_revision;
      entry->state = std::move(next);
      entry->synced = true;
      if (!entry->active_menu.isNull()) {
        if (entry->state.effective_disabled() || dismiss_bumped) {
          dismiss_quick_accessories(*entry);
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
