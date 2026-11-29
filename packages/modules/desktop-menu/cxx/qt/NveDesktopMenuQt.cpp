#include "NveDesktopMenuQt.hpp"

#include <cmath>
#include <mutex>
#include <unordered_map>
#include <utility>
#include <vector>

#include <QActionGroup>
#include <QCursor>
#include <QIcon>
#include <QImage>
#include <QKeySequence>
#include <QMenu>
#include <QPixmap>
#include <QPointer>
#include <QSystemTrayIcon>

#include <nve/desktop_menu/desktop_menu_common.hpp>

namespace nve::desktop_menu {
namespace {

using nve::hybrid::ContextMenuRequest;
using nve::hybrid::DesktopMenuCapabilities;
using nve::hybrid::DesktopMenuHostRegistration;
using nve::hybrid::MenuEventSource;
using nve::hybrid::MenuItemKind;
using nve::hybrid::MenuItemPatch;
using nve::hybrid::MenuItemSpec;
using nve::hybrid::PredefinedMenuRole;
using nve::hybrid::TrayIconSpec;
using nve::hybrid::TrayTrigger;

QString qstr(std::string_view sv) {
  return QString::fromUtf8(sv.data(), static_cast<qsizetype>(sv.size()));
}

QKeySequence qt_shortcut(std::string_view spec) {
  const auto parsed = parse_accelerator(spec);
  if (!parsed.has_value()) return QKeySequence();
  return QKeySequence::fromString(qstr(format_accelerator_non_macos(*parsed)));
}

QAction::MenuRole qt_menu_role(PredefinedMenuRole role) {
  switch (role) {
    case PredefinedMenuRole::About: return QAction::AboutRole;
    case PredefinedMenuRole::Quit: return QAction::QuitRole;
    default: return QAction::NoRole;
  }
}

QIcon qt_icon_from_rgba(uint32_t w, uint32_t h, const std::vector<uint8_t>& rgba) {
  if (rgba.empty() || w == 0u || h == 0u) return QIcon();
  QImage img(rgba.data(), static_cast<int>(w), static_cast<int>(h), static_cast<qsizetype>(w * 4u),
             QImage::Format_RGBA8888);
  return QIcon(QPixmap::fromImage(img.copy()));
}

}  // namespace

struct QtDesktopMenuHost::Impl {
  mutable std::mutex mu;
  NveDirectEventSink event_sink{nullptr, nullptr};
  NveSurfaceToken target_surface{0u, 0u};

  std::unique_ptr<QMenuBar> owned_app_bar;
  std::unordered_map<uint32_t, QPointer<QAction>> app_actions;

  struct WindowMenuEntry {
    QPointer<QWidget> widget;
    QPointer<QMenuBar> external_bar;
    std::unique_ptr<QMenuBar> owned_bar;
    std::unordered_map<uint32_t, QPointer<QAction>> actions;
  };
  std::unordered_map<uint64_t, WindowMenuEntry> windows;

  struct TrayEntry {
    std::unique_ptr<QSystemTrayIcon> tray;
    std::unique_ptr<QMenu> menu;
    std::unordered_map<uint32_t, QPointer<QAction>> actions;
  };
  std::unordered_map<uint32_t, TrayEntry> trays;

  explicit Impl(NveDirectEventSink sink) : event_sink(sink) {}

  void push_action(MenuEventSource source, uint64_t window_id, uint32_t item_id) {
    NveDirectEventSink sink{};
    NveSurfaceToken surface{};
    {
      std::lock_guard<std::mutex> lock(mu);
      sink = event_sink;
      surface = target_surface;
    }
    (void)DesktopMenuHostRegistration::pushMenuAction(sink, surface, source, window_id, item_id);
  }

  void push_tray(uint32_t tray_id, TrayTrigger trigger, float x, float y) {
    NveDirectEventSink sink{};
    NveSurfaceToken surface{};
    {
      std::lock_guard<std::mutex> lock(mu);
      sink = event_sink;
      surface = target_surface;
    }
    (void)DesktopMenuHostRegistration::pushTrayActivated(sink, surface, tray_id, trigger, x, y);
  }

  template <typename RootContainer>
  void populate_menu(RootContainer* root, const std::vector<MenuItemSpec>& items,
                     MenuEventSource source, uint64_t window_id,
                     std::unordered_map<uint32_t, QPointer<QAction>>& out_actions) {
    root->clear();
    out_actions.clear();

    std::unordered_map<uint32_t, QMenu*> menus_by_parent;
    std::unordered_map<uint64_t, QActionGroup*> radio_groups;

    for (const auto& spec : items) {
      QMenu* parent_menu = nullptr;
      if (spec.parentId != 0u) {
        const auto pit = menus_by_parent.find(spec.parentId);
        if (pit == menus_by_parent.end()) {
          throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "missing parent submenu");
        }
        parent_menu = pit->second;
      }

      if (spec.kind == MenuItemKind::Separator) {
        if (parent_menu) parent_menu->addSeparator();
        continue;
      }

      const std::string label =
          spec.label.empty() && spec.kind == MenuItemKind::Predefined
              ? predefined_role_default_label(spec.role)
              : spec.label;

      if (spec.kind == MenuItemKind::Submenu) {
        QMenu* sub = parent_menu ? parent_menu->addMenu(qstr(label)) : root->addMenu(qstr(label));
        sub->setEnabled(spec.enabled);
        menus_by_parent.emplace(spec.id, sub);
        if (QAction* ma = sub->menuAction()) {
          out_actions.emplace(spec.id, QPointer<QAction>(ma));
        }
        continue;
      }

      QAction* act = parent_menu ? parent_menu->addAction(qstr(label)) : root->addAction(qstr(label));
      act->setEnabled(spec.enabled);
      if (!spec.accelerator.empty()) {
        const QKeySequence seq = qt_shortcut(spec.accelerator);
        if (!seq.isEmpty()) act->setShortcut(seq);
      }
      if (spec.kind == MenuItemKind::Predefined) {
        act->setMenuRole(qt_menu_role(spec.role));
      }
      if (spec.kind == MenuItemKind::Checkbox || spec.kind == MenuItemKind::Radio) {
        act->setCheckable(true);
        act->setChecked(spec.checked);
        if (spec.kind == MenuItemKind::Radio && spec.radioGroup != 0u) {
          const uint64_t gk =
              (static_cast<uint64_t>(spec.parentId) << 16u) | static_cast<uint64_t>(spec.radioGroup);
          QActionGroup*& grp = radio_groups[gk];
          if (!grp) {
            grp = new QActionGroup(parent_menu ? static_cast<QObject*>(parent_menu)
                                               : static_cast<QObject*>(root));
            grp->setExclusive(true);
          }
          grp->addAction(act);
        }
      }
      const uint32_t id = spec.id;
      QObject::connect(act, &QAction::triggered, act, [this, source, window_id, id](bool) {
        this->push_action(source, window_id, id);
      });
      out_actions.emplace(spec.id, QPointer<QAction>(act));
    }
  }

  QAction* find_action_locked(uint32_t item_id) const {
    if (const auto it = app_actions.find(item_id); it != app_actions.end() && it->second) {
      return it->second.data();
    }
    for (const auto& [_, win] : windows) {
      if (const auto it = win.actions.find(item_id); it != win.actions.end() && it->second) {
        return it->second.data();
      }
    }
    for (const auto& [_, tray] : trays) {
      if (const auto it = tray.actions.find(item_id); it != tray.actions.end() && it->second) {
        return it->second.data();
      }
    }
    return nullptr;
  }
};

QtDesktopMenuHost::QtDesktopMenuHost(NveDirectEventSink event_sink)
    : impl_(std::make_unique<Impl>(event_sink)) {}

QtDesktopMenuHost::~QtDesktopMenuHost() = default;

void QtDesktopMenuHost::set_event_sink(NveDirectEventSink sink) noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  impl_->event_sink = sink;
}

void QtDesktopMenuHost::set_target_surface(NveSurfaceToken token) noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  impl_->target_surface = token;
}

void QtDesktopMenuHost::attach_window(uint64_t window_id, QWidget* window, QMenuBar* menu_bar) {
  std::lock_guard<std::mutex> lock(impl_->mu);
  auto& entry = impl_->windows[window_id];
  entry.widget = window;
  entry.external_bar = menu_bar;
}

void QtDesktopMenuHost::detach_window(uint64_t window_id) {
  std::lock_guard<std::mutex> lock(impl_->mu);
  impl_->windows.erase(window_id);
}

DesktopMenuCapabilities QtDesktopMenuHost::capabilities(NveSurfaceToken) {
  return DesktopMenuCapabilities{
#ifdef __APPLE__
      .hasAppMenuBar = true,
#else
      .hasAppMenuBar = false,
#endif
      .hasWindowMenuBar = true,
      .hasNativeContextMenu = true,
      .hasSystemTray = QSystemTrayIcon::isSystemTrayAvailable(),
  };
}

void QtDesktopMenuHost::setAppMenu(NveSurfaceToken, const std::vector<MenuItemSpec>& items) {
  validate_menu_items(items);
  std::lock_guard<std::mutex> lock(impl_->mu);
  if (!impl_->owned_app_bar) {
    impl_->owned_app_bar = std::make_unique<QMenuBar>(nullptr);
  }
  impl_->populate_menu(impl_->owned_app_bar.get(), items, MenuEventSource::AppMenuBar, 0u,
                       impl_->app_actions);
}

void QtDesktopMenuHost::setWindowMenu(NveSurfaceToken, uint64_t windowId,
                                      const std::vector<MenuItemSpec>& items) {
  validate_menu_items(items);
  std::lock_guard<std::mutex> lock(impl_->mu);
  auto& entry = impl_->windows[windowId];
  QMenuBar* bar = entry.external_bar.data();
  if (!bar) {
    if (!entry.owned_bar) {
      entry.owned_bar = std::make_unique<QMenuBar>(entry.widget.data());
    }
    bar = entry.owned_bar.get();
  }
  impl_->populate_menu(bar, items, MenuEventSource::WindowMenuBar, windowId, entry.actions);
}

void QtDesktopMenuHost::updateItem(NveSurfaceToken, const MenuItemPatch& patch) {
  validate_menu_item_patch(patch);
  std::lock_guard<std::mutex> lock(impl_->mu);
  QAction* act = impl_->find_action_locked(patch.itemId);
  if (!act) {
    throw nve::host::DirectError(NVE_MOD_NOT_FOUND, "menu item id not found");
  }
  if (patch.label.has_value()) act->setText(qstr(*patch.label));
  if (patch.enabled.has_value()) act->setEnabled(*patch.enabled);
  if (patch.checked.has_value() && act->isCheckable()) act->setChecked(*patch.checked);
}

void QtDesktopMenuHost::showContextMenu(NveSurfaceToken surface, const ContextMenuRequest& req) {
  validate_context_menu_request(req);

  QWidget* parent = nullptr;
  NveDirectEventSink sink{};
  NveSurfaceToken target = surface;
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    sink = impl_->event_sink;
    if (target.surface_id == 0u) target = impl_->target_surface;
    if (auto it = impl_->windows.find(req.windowId); it != impl_->windows.end()) {
      parent = it->second.widget.data();
    }
  }

  auto* menu = new QMenu(parent);
  menu->setAttribute(Qt::WA_DeleteOnClose, true);
  std::unordered_map<uint32_t, QPointer<QAction>> unused_actions;
  impl_->populate_menu(menu, req.items, MenuEventSource::ContextMenu, req.windowId, unused_actions);

  const uint64_t req_id = req.requestId;
  QObject::connect(menu, &QMenu::aboutToHide, menu, [sink, target, req_id, menu]() {
    (void)DesktopMenuHostRegistration::pushContextMenuClosed(sink, target, req_id);
    menu->deleteLater();
  });

  const QPoint local_pt(static_cast<int>(std::lround(req.x)), static_cast<int>(std::lround(req.y)));
  const QPoint global_pt = parent ? parent->mapToGlobal(local_pt) : local_pt;
  // Non-blocking popup (never calls `QMenu::exec()`).
  menu->popup(global_pt);
}

void QtDesktopMenuHost::setTrayIcon(NveSurfaceToken, const TrayIconSpec& spec) {
  validate_tray_icon_spec(spec);
  if (!QSystemTrayIcon::isSystemTrayAvailable()) {
    throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "QSystemTrayIcon unavailable on current platform");
  }
  std::lock_guard<std::mutex> lock(impl_->mu);
  auto& entry = impl_->trays[spec.trayId];
  if (!entry.tray) {
    entry.tray = std::make_unique<QSystemTrayIcon>();
    const uint32_t tid = spec.trayId;
    QObject::connect(
        entry.tray.get(),
        &QSystemTrayIcon::activated,
        entry.tray.get(),
        [this, tid](QSystemTrayIcon::ActivationReason reason) {
          TrayTrigger trigger = TrayTrigger::LeftClick;
          if (reason == QSystemTrayIcon::DoubleClick) trigger = TrayTrigger::DoubleClick;
          else if (reason == QSystemTrayIcon::Context) trigger = TrayTrigger::RightClick;
          const QPoint pos = QCursor::pos();
          impl_->push_tray(tid, trigger, static_cast<float>(pos.x()), static_cast<float>(pos.y()));
        });
  }
  entry.tray->setToolTip(qstr(spec.tooltip));
  entry.tray->setIcon(qt_icon_from_rgba(spec.iconWidth, spec.iconHeight, spec.iconRgba));
  if (!spec.menuItems.empty()) {
    if (!entry.menu) entry.menu = std::make_unique<QMenu>();
    impl_->populate_menu(entry.menu.get(), spec.menuItems, MenuEventSource::TrayMenu, 0u,
                         entry.actions);
    entry.tray->setContextMenu(entry.menu.get());
  } else {
    entry.tray->setContextMenu(nullptr);
    entry.menu.reset();
    entry.actions.clear();
  }
  entry.tray->show();
}

void QtDesktopMenuHost::removeTrayIcon(NveSurfaceToken, uint32_t trayId) {
  validate_tray_id(trayId);
  std::lock_guard<std::mutex> lock(impl_->mu);
  const auto it = impl_->trays.find(trayId);
  if (it == impl_->trays.end()) {
    throw nve::host::DirectError(NVE_MOD_NOT_FOUND, "tray_id not found");
  }
  if (it->second.tray) it->second.tray->hide();
  impl_->trays.erase(it);
}

QMenuBar* QtDesktopMenuHost::app_menu_bar() const noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  return impl_->owned_app_bar.get();
}

QMenuBar* QtDesktopMenuHost::window_menu_bar(uint64_t window_id) const noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  const auto it = impl_->windows.find(window_id);
  if (it == impl_->windows.end()) return nullptr;
  return it->second.external_bar ? it->second.external_bar.data() : it->second.owned_bar.get();
}

QAction* QtDesktopMenuHost::action_for_item(uint32_t item_id) const noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  return impl_->find_action_locked(item_id);
}

}  // namespace nve::desktop_menu
