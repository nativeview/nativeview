#include "NveDesktopMenuQt.hpp"

#include <algorithm>
#include <cmath>
#include <mutex>
#include <optional>
#include <type_traits>
#include <unordered_map>
#include <utility>
#include <vector>

#include <QActionGroup>
#include <QCoreApplication>
#include <QCursor>
#include <QGuiApplication>
#include <QIcon>
#include <QImage>
#include <QKeySequence>
#include <QMenu>
#include <QMetaObject>
#include <QPixmap>
#include <QPointer>
#include <QScreen>
#include <QSystemTrayIcon>

#include <nve/desktop_menu/desktop_menu_common.hpp>
#include <nve/os_modules/ui_dispatch_qt.hpp>

namespace nve::desktop_menu {
namespace {

using nve::hybrid::BarEdge;
using nve::hybrid::ContextMenuRequest;
using nve::hybrid::DesktopMenuCapabilities;
using nve::hybrid::MenuEventSource;
using nve::hybrid::MenuItemKind;
using nve::hybrid::MenuItemPatch;
using nve::hybrid::MenuItemSpec;
using nve::hybrid::PredefinedMenuRole;
using nve::hybrid::TrayAnchorRect;
using nve::hybrid::TrayIconFrame;
using nve::hybrid::TrayIconPatch;
using nve::hybrid::TrayIconSpec;
using nve::hybrid::TrayTrigger;

QString qstr(std::string_view sv) {
  return QString::fromUtf8(sv.data(), static_cast<qsizetype>(sv.size()));
}

QKeySequence qt_shortcut(std::string_view spec) {
  const auto parsed = parse_accelerator(spec);
  if (!parsed.has_value()) return QKeySequence();
  return QKeySequence::fromString(qstr(format_accelerator_qt(*parsed)), QKeySequence::PortableText);
}

QAction::MenuRole qt_menu_role(PredefinedMenuRole role) {
  switch (role) {
    case PredefinedMenuRole::About: return QAction::AboutRole;
    case PredefinedMenuRole::Quit: return QAction::QuitRole;
    default: return QAction::NoRole;
  }
}

QIcon qt_icon_from_frames(const std::vector<TrayIconFrame>& frames, bool is_template) {
  QIcon icon;
  for (const auto& f : frames) {
    if (f.rgba.empty() || f.width == 0u || f.height == 0u) continue;
    QImage img(f.rgba.data(), static_cast<int>(f.width), static_cast<int>(f.height),
               static_cast<qsizetype>(f.width * 4u), QImage::Format_RGBA8888);
    QPixmap pm = QPixmap::fromImage(img.copy());
    if (f.scaleX100 > 0u) {
      pm.setDevicePixelRatio(static_cast<qreal>(f.scaleX100) / 100.0);
    }
    icon.addPixmap(pm);
  }
  icon.setIsMask(is_template);
  return icon;
}

TrayAnchorRect qt_tray_anchor(const QSystemTrayIcon* tray, bool allow_cursor_fallback) {
  TrayAnchorRect out{};
  out.scaleFactor = 1.0f;
  out.barEdge = BarEdge::Top;
  const QRect g = tray ? tray->geometry() : QRect();
  QPoint sample = g.isEmpty() ? QCursor::pos() : g.center();
  QScreen* screen = QGuiApplication::screenAt(sample);
  if (screen == nullptr) screen = QGuiApplication::primaryScreen();
  if (screen != nullptr) {
    out.scaleFactor = static_cast<float>(screen->devicePixelRatio());
    const QRect sg = screen->geometry();
    if (sample.y() > sg.y() + sg.height() / 2) out.barEdge = BarEdge::Bottom;
  }
  if (!g.isEmpty()) {
    out.x = static_cast<float>(g.x());
    out.y = static_cast<float>(g.y());
    out.width = static_cast<float>(g.width());
    out.height = static_cast<float>(g.height());
    out.isExact = true;
  } else if (allow_cursor_fallback) {
    out.x = static_cast<float>(sample.x());
    out.y = static_cast<float>(sample.y());
    out.width = 1.0f;
    out.height = 1.0f;
    out.isExact = false;
  }
  return out;
}

}  // namespace

struct QtDesktopMenuHost::Impl {
  std::shared_ptr<nve::os_modules::UiDispatchGate> dispatch_gate;
  std::shared_ptr<SinkGuard> sink_guard;
  mutable std::mutex mu;

  // Always tracked with QPointer so Qt parent-child deletion can never cause a double-free.
  QPointer<QMenuBar> owned_app_bar;
  std::unordered_map<uint32_t, QPointer<QAction>> app_actions;
  std::vector<QPointer<QActionGroup>> app_radio_groups;

  struct WindowMenuEntry {
    QPointer<QWidget> widget;
    QPointer<QMenuBar> external_bar;
    QPointer<QMenuBar> owned_bar;
    std::unordered_map<uint32_t, QPointer<QAction>> actions;
    std::vector<QPointer<QActionGroup>> radio_groups;
  };
  std::unordered_map<uint32_t, WindowMenuEntry> windows;

  struct TrayPopupState {
    QPointer<QMenu> menu;
    bool menu_on_left = false;
  };

  struct TrayEntry {
    QPointer<QSystemTrayIcon> tray;
    QPointer<QMenu> menu;
    std::shared_ptr<TrayPopupState> popup_state;
    bool visible = true;
    bool menu_on_left_click = false;
    std::string title;
    std::string tooltip;
    std::unordered_map<uint32_t, QPointer<QAction>> actions;
    std::vector<QPointer<QActionGroup>> radio_groups;
  };
  std::unordered_map<uint32_t, TrayEntry> trays;

  std::vector<QPointer<QMenu>> active_popups;

  void emit_tray_availability() noexcept {
    QCoreApplication* app = QCoreApplication::instance();
    if (app == nullptr) return;
    if (nve::os_modules::is_on_qt_main_thread(*dispatch_gate)) {
      (void)sink_guard->emit_tray_availability_changed(QSystemTrayIcon::isSystemTrayAvailable());
    } else if (!dispatch_gate->is_closed()) {
      auto guard = sink_guard;
      QMetaObject::invokeMethod(
          app,
          [guard]() {
            (void)guard->emit_tray_availability_changed(QSystemTrayIcon::isSystemTrayAvailable());
          },
          Qt::QueuedConnection);
    }
  }

  Impl(NveDirectEventSink sink, std::shared_ptr<nve::os_modules::UiDispatchGate> gate)
      : dispatch_gate(gate ? std::move(gate) : std::make_shared<nve::os_modules::UiDispatchGate>()),
        sink_guard(std::make_shared<SinkGuard>(sink)) {
    if (sink.emit_fn != nullptr) {
      emit_tray_availability();
    }
  }

  ~Impl() { shutdown_all(); }

  static void clear_radio_groups_on_main(std::vector<QPointer<QActionGroup>>& groups) noexcept {
    for (auto& g : groups) {
      if (!g.isNull()) delete g.data();
    }
    groups.clear();
  }

  template <typename RootContainer>
  void populate_menu_on_main(RootContainer* root, const std::vector<MenuItemSpec>& items,
                             MenuEventSource source, uint32_t surface_id,
                             std::unordered_map<uint32_t, QPointer<QAction>>& out_actions,
                             std::vector<QPointer<QActionGroup>>& out_radio_groups,
                             NveSurfaceToken surface_override = NveSurfaceToken{0u, 0u}) {
    clear_radio_groups_on_main(out_radio_groups);
    root->clear();
    out_actions.clear();

    std::unordered_map<uint32_t, QMenu*> menus_by_parent;
    std::unordered_map<uint64_t, QActionGroup*> radio_groups;
    auto guard = sink_guard;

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
        if (parent_menu != nullptr) {
          parent_menu->addSeparator();
        } else if constexpr (std::is_same_v<RootContainer, QMenu>) {
          root->addSeparator();
        }
        continue;
      }

      const std::string raw_label =
          spec.label.empty() && spec.kind == MenuItemKind::Predefined
              ? predefined_role_default_label(spec.role)
              : spec.label;
      const QString escaped_label = qstr(escape_mnemonic_ampersand(raw_label));

      if (spec.kind == MenuItemKind::Submenu) {
        QMenu* sub = parent_menu ? parent_menu->addMenu(escaped_label) : root->addMenu(escaped_label);
        sub->setEnabled(spec.enabled);
        menus_by_parent.emplace(spec.id, sub);
        if (QAction* ma = sub->menuAction()) {
          out_actions.emplace(spec.id, QPointer<QAction>(ma));
        }
        continue;
      }

      QAction* act = parent_menu ? parent_menu->addAction(escaped_label) : root->addAction(escaped_label);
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
            out_radio_groups.emplace_back(grp);
          }
          grp->addAction(act);
        }
      }
      const uint32_t id = spec.id;
      // Captures only shared `SinkGuard` — never raw `Impl*` or raw `NveDirectEventSink`.
      QObject::connect(act, &QAction::triggered, act,
                       [guard, source, surface_id, id, surface_override](bool) {
                         (void)guard->emit_menu_action(source, surface_id, id, surface_override);
                       });
      out_actions.emplace(spec.id, QPointer<QAction>(act));
    }
  }

  std::vector<QAction*> find_all_actions_locked(uint32_t item_id) const {
    std::vector<QAction*> out;
    if (const auto it = app_actions.find(item_id); it != app_actions.end() && it->second) {
      out.push_back(it->second.data());
    }
    for (const auto& [_, win] : windows) {
      if (const auto it = win.actions.find(item_id); it != win.actions.end() && it->second) {
        out.push_back(it->second.data());
      }
    }
    for (const auto& [_, tray] : trays) {
      if (const auto it = tray.actions.find(item_id); it != tray.actions.end() && it->second) {
        out.push_back(it->second.data());
      }
    }
    return out;
  }

  QAction* find_first_action_locked(uint32_t item_id) const {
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

  void prune_popups_locked() {
    active_popups.erase(
        std::remove_if(active_popups.begin(), active_popups.end(),
                       [](const QPointer<QMenu>& p) { return p.isNull(); }),
        active_popups.end());
  }

  void teardown_on_main() noexcept {
    std::vector<QPointer<QMenu>> popups;
    QPointer<QMenuBar> app_bar;
    std::vector<QPointer<QActionGroup>> old_app_groups;
    std::vector<WindowMenuEntry> old_windows;
    std::vector<TrayEntry> old_trays;
    {
      std::lock_guard<std::mutex> lock(mu);
      popups = std::move(active_popups);
      active_popups.clear();
      app_bar = owned_app_bar;
      owned_app_bar.clear();
      app_actions.clear();
      old_app_groups = std::move(app_radio_groups);
      app_radio_groups.clear();
      old_windows.reserve(windows.size());
      for (auto& [_, w] : windows) old_windows.push_back(std::move(w));
      windows.clear();
      old_trays.reserve(trays.size());
      for (auto& [_, t] : trays) old_trays.push_back(std::move(t));
      trays.clear();
    }

    for (auto& popup : popups) {
      if (!popup.isNull()) {
        popup->close();
        popup->deleteLater();
      }
    }
    for (auto& win : old_windows) {
      clear_radio_groups_on_main(win.radio_groups);
      if (!win.external_bar.isNull()) {
        win.external_bar->clear();
      }
      if (!win.owned_bar.isNull()) {
        delete win.owned_bar.data();
      }
    }
    for (auto& tray : old_trays) {
      clear_radio_groups_on_main(tray.radio_groups);
      if (!tray.tray.isNull()) {
        tray.tray->setContextMenu(nullptr);
        tray.tray->hide();
        delete tray.tray.data();
      }
      if (!tray.menu.isNull()) {
        delete tray.menu.data();
      }
    }
    clear_radio_groups_on_main(old_app_groups);
    if (!app_bar.isNull()) {
      delete app_bar.data();
    }
  }

  void shutdown_all() noexcept {
    sink_guard->invalidate();
    if (nve::os_modules::is_on_qt_main_thread(*dispatch_gate)) {
      teardown_on_main();
    } else if (!dispatch_gate->is_closed()) {
      try {
        nve::os_modules::run_sync_on_qt_main(dispatch_gate, [this] { teardown_on_main(); });
      } catch (...) {
      }
    }
  }
};

QtDesktopMenuHost::QtDesktopMenuHost(NveDirectEventSink event_sink,
                                     std::shared_ptr<nve::os_modules::UiDispatchGate> dispatch_gate)
    : impl_(std::make_unique<Impl>(event_sink, std::move(dispatch_gate))) {}

QtDesktopMenuHost::~QtDesktopMenuHost() = default;

void QtDesktopMenuHost::shutdown() noexcept {
  if (impl_) impl_->shutdown_all();
}

void QtDesktopMenuHost::set_event_sink(NveDirectEventSink sink) noexcept {
  if (!impl_) return;
  impl_->sink_guard->set_sink(sink);
  if (sink.emit_fn != nullptr) {
    impl_->emit_tray_availability();
  }
}

void QtDesktopMenuHost::set_target_surface(NveSurfaceToken token) noexcept {
  if (impl_) impl_->sink_guard->set_target_surface(token);
}

void QtDesktopMenuHost::attach_window(uint32_t surface_id, QWidget* window, QMenuBar* menu_bar) {
  nve::os_modules::run_sync_on_qt_main(impl_->dispatch_gate, [&] {
    std::lock_guard<std::mutex> lock(impl_->mu);
    auto& entry = impl_->windows[surface_id];
    entry.widget = window;
    entry.external_bar = menu_bar;
  });
}

void QtDesktopMenuHost::detach_window(uint32_t surface_id) {
  try {
    nve::os_modules::run_sync_on_qt_main(impl_->dispatch_gate, [&] {
      QPointer<QMenuBar> ext_bar;
      QPointer<QMenuBar> own_bar;
      std::vector<QPointer<QActionGroup>> groups;
      {
        std::lock_guard<std::mutex> lock(impl_->mu);
        auto it = impl_->windows.find(surface_id);
        if (it == impl_->windows.end()) return;
        ext_bar = it->second.external_bar;
        own_bar = it->second.owned_bar;
        groups = std::move(it->second.radio_groups);
        impl_->windows.erase(it);
      }
      Impl::clear_radio_groups_on_main(groups);
      if (!ext_bar.isNull()) ext_bar->clear();
      if (!own_bar.isNull()) delete own_bar.data();
    });
  } catch (...) {
  }
}

DesktopMenuCapabilities QtDesktopMenuHost::capabilities(NveSurfaceToken) {
  return nve::os_modules::run_sync_on_qt_main(impl_->dispatch_gate, [] {
    const bool has_tray = QSystemTrayIcon::isSystemTrayAvailable();
    return DesktopMenuCapabilities{
#ifdef Q_OS_MACOS
        .hasAppMenuBar = true,
#else
        .hasAppMenuBar = false,
#endif
        .hasWindowMenuBar = true,
        .hasNativeContextMenu = true,
        .hasSystemTray = has_tray,
        .hasTrayTitle = false,
        .hasTrayAnchorRect = has_tray,
        .hasTraySplitClicks = has_tray,
        .reserved = 0u,
    };
  });
}

void QtDesktopMenuHost::setAppMenu(NveSurfaceToken, const std::vector<MenuItemSpec>& items) {
  validate_menu_items(items);
#ifndef Q_OS_MACOS
  throw nve::host::DirectError(
      NVE_MOD_UNSUPPORTED, "Qt global app menu bar is macOS-only; use set_window_menu");
#else
  nve::os_modules::run_sync_on_qt_main(impl_->dispatch_gate, [&] {
    std::lock_guard<std::mutex> lock(impl_->mu);
    if (impl_->owned_app_bar.isNull()) {
      impl_->owned_app_bar = new QMenuBar(nullptr);
    }
    impl_->populate_menu_on_main(impl_->owned_app_bar.data(), items, MenuEventSource::AppMenuBar, 0u,
                                 impl_->app_actions, impl_->app_radio_groups);
  });
#endif
}

void QtDesktopMenuHost::setWindowMenu(NveSurfaceToken, uint32_t surfaceId,
                                      const std::vector<MenuItemSpec>& items) {
  validate_menu_items(items);
  nve::os_modules::run_sync_on_qt_main(impl_->dispatch_gate, [&] {
    std::lock_guard<std::mutex> lock(impl_->mu);
    auto& entry = impl_->windows[surfaceId];
    QMenuBar* bar = entry.external_bar.data();
    if (bar == nullptr) {
      if (entry.owned_bar.isNull()) {
        entry.owned_bar = new QMenuBar(entry.widget.data());
      }
      bar = entry.owned_bar.data();
    }
    impl_->populate_menu_on_main(bar, items, MenuEventSource::WindowMenuBar, surfaceId,
                                 entry.actions, entry.radio_groups);
  });
}

void QtDesktopMenuHost::updateItem(NveSurfaceToken, const MenuItemPatch& patch) {
  validate_menu_item_patch(patch);
  nve::os_modules::run_sync_on_qt_main(impl_->dispatch_gate, [&] {
    std::lock_guard<std::mutex> lock(impl_->mu);
    auto actions = impl_->find_all_actions_locked(patch.itemId);
    if (actions.empty()) {
      throw nve::host::DirectError(NVE_MOD_NOT_FOUND, "menu item id not found");
    }
    for (QAction* act : actions) {
      if (patch.label.has_value()) {
        act->setText(qstr(escape_mnemonic_ampersand(*patch.label)));
      }
      if (patch.enabled.has_value()) act->setEnabled(*patch.enabled);
      if (patch.checked.has_value() && act->isCheckable()) act->setChecked(*patch.checked);
    }
  });
}

void QtDesktopMenuHost::showContextMenu(NveSurfaceToken surface, const ContextMenuRequest& req) {
  validate_context_menu_request(req);
  nve::os_modules::run_sync_on_qt_main(impl_->dispatch_gate, [&] {
    QWidget* parent = nullptr;
    if (req.surfaceId != 0u) {
      std::lock_guard<std::mutex> lock(impl_->mu);
      if (auto it = impl_->windows.find(req.surfaceId); it != impl_->windows.end()) {
        parent = it->second.widget.data();
      }
    }

    auto* menu = new QMenu(parent);
    menu->setAttribute(Qt::WA_DeleteOnClose, true);
    std::unordered_map<uint32_t, QPointer<QAction>> unused_actions;
    std::vector<QPointer<QActionGroup>> unused_groups;
    impl_->populate_menu_on_main(menu, req.items, MenuEventSource::ContextMenu, req.surfaceId,
                                 unused_actions, unused_groups, surface);

    auto guard = impl_->sink_guard;
    const uint64_t req_id = req.requestId;
    QPointer<QMenu> weak_menu(menu);
    QObject::connect(menu, &QMenu::aboutToHide, menu, [guard, surface, req_id, weak_menu]() {
      (void)guard->emit_context_menu_closed(req_id, surface);
      if (!weak_menu.isNull()) weak_menu->deleteLater();
    });
    {
      std::lock_guard<std::mutex> lock(impl_->mu);
      impl_->prune_popups_locked();
      impl_->active_popups.push_back(weak_menu);
    }

    const QPoint local_pt(static_cast<int>(std::lround(req.x)), static_cast<int>(std::lround(req.y)));
    const QPoint global_pt =
        parent ? parent->mapToGlobal(local_pt)
               : ((req.surfaceId == 0u && req.x == 0.0f && req.y == 0.0f) ? QCursor::pos() : local_pt);
    // Non-blocking popup (never calls `QMenu::exec()`).
    menu->popup(global_pt);
  });
}

void QtDesktopMenuHost::setTrayIcon(NveSurfaceToken, const TrayIconSpec& spec) {
  validate_tray_icon_spec(spec);
  nve::os_modules::run_sync_on_qt_main(impl_->dispatch_gate, [&] {
    if (!QSystemTrayIcon::isSystemTrayAvailable()) {
      throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "QSystemTrayIcon unavailable on current platform");
    }
    std::lock_guard<std::mutex> lock(impl_->mu);
    auto& entry = impl_->trays[spec.trayId];
    const bool created = entry.tray.isNull();
    if (!entry.popup_state) {
      entry.popup_state = std::make_shared<Impl::TrayPopupState>();
    }
    if (created) {
      entry.tray = new QSystemTrayIcon();
      auto guard = impl_->sink_guard;
      auto popup_state = entry.popup_state;
      const uint32_t tid = spec.trayId;
      QPointer<QSystemTrayIcon> weak_tray = entry.tray;
      // Captures only shared `SinkGuard`, shared `TrayPopupState`, and `QPointer` — never raw `this`.
      QObject::connect(
          entry.tray.data(),
          &QSystemTrayIcon::activated,
          entry.tray.data(),
          [guard, popup_state, tid, weak_tray](QSystemTrayIcon::ActivationReason reason) {
            const QPointer<QMenu> popup_menu = popup_state ? popup_state->menu : QPointer<QMenu>();
            const bool menu_on_left = popup_state && popup_state->menu_on_left;
            const bool has_menu = !popup_menu.isNull() && !popup_menu->isEmpty();
            if (has_menu && reason == QSystemTrayIcon::Context) {
              if (!menu_on_left) {
                popup_menu->popup(QCursor::pos());
              }
              return;
            }
            if (has_menu && menu_on_left && reason == QSystemTrayIcon::Trigger) {
              popup_menu->popup(QCursor::pos());
              return;
            }
            TrayTrigger trigger = TrayTrigger::LeftClick;
            if (reason == QSystemTrayIcon::DoubleClick) trigger = TrayTrigger::DoubleClick;
            else if (reason == QSystemTrayIcon::Context) trigger = TrayTrigger::RightClick;
            else if (reason == QSystemTrayIcon::MiddleClick) trigger = TrayTrigger::MiddleClick;
            const TrayAnchorRect anchor = qt_tray_anchor(weak_tray.data(), /*allow_cursor_fallback=*/true);
            (void)guard->emit_tray_activated(tid, trigger, anchor);
          });
    }
    entry.title = spec.title;
    entry.tooltip = spec.tooltip;
    entry.visible = spec.visible;
    entry.menu_on_left_click = spec.menuOnLeftClick;
    entry.popup_state->menu_on_left = spec.menuOnLeftClick;
    entry.tray->setToolTip(qstr(spec.tooltip.empty() ? spec.accessibleLabel : spec.tooltip));
    entry.tray->setIcon(qt_icon_from_frames(spec.iconFrames, spec.isTemplate));
    if (!spec.menuItems.empty()) {
      if (entry.menu.isNull()) entry.menu = new QMenu();
      impl_->populate_menu_on_main(entry.menu.data(), spec.menuItems, MenuEventSource::TrayMenu, 0u,
                                   entry.actions, entry.radio_groups);
      entry.popup_state->menu = entry.menu;
      entry.tray->setContextMenu(spec.menuOnLeftClick ? entry.menu.data() : nullptr);
    } else {
      Impl::clear_radio_groups_on_main(entry.radio_groups);
      entry.tray->setContextMenu(nullptr);
      if (!entry.menu.isNull()) {
        delete entry.menu.data();
        entry.menu.clear();
      }
      entry.popup_state->menu.clear();
      entry.actions.clear();
    }
    entry.tray->setVisible(spec.visible);
  });
}

void QtDesktopMenuHost::updateTrayIcon(NveSurfaceToken, const TrayIconPatch& patch) {
  validate_tray_icon_patch(patch);
  nve::os_modules::run_sync_on_qt_main(impl_->dispatch_gate, [&] {
    std::lock_guard<std::mutex> lock(impl_->mu);
    const auto it = impl_->trays.find(patch.trayId);
    if (it == impl_->trays.end()) {
      throw nve::host::DirectError(NVE_MOD_NOT_FOUND, "tray_id not found");
    }
    auto& entry = it->second;
    if (patch.title.has_value()) entry.title = *patch.title;
    if (patch.tooltip.has_value()) {
      entry.tooltip = *patch.tooltip;
      if (!entry.tray.isNull()) entry.tray->setToolTip(qstr(*patch.tooltip));
    }
    if (patch.visible.has_value()) {
      entry.visible = *patch.visible;
      if (!entry.tray.isNull()) entry.tray->setVisible(entry.visible);
    }
  });
}

void QtDesktopMenuHost::removeTrayIcon(NveSurfaceToken, uint32_t trayId) {
  validate_tray_id(trayId);
  nve::os_modules::run_sync_on_qt_main(impl_->dispatch_gate, [&] {
    QPointer<QSystemTrayIcon> tray;
    QPointer<QMenu> menu;
    std::vector<QPointer<QActionGroup>> groups;
    {
      std::lock_guard<std::mutex> lock(impl_->mu);
      const auto it = impl_->trays.find(trayId);
      if (it == impl_->trays.end()) {
        throw nve::host::DirectError(NVE_MOD_NOT_FOUND, "tray_id not found");
      }
      tray = it->second.tray;
      menu = it->second.menu;
      groups = std::move(it->second.radio_groups);
      impl_->trays.erase(it);
    }
    Impl::clear_radio_groups_on_main(groups);
    if (!tray.isNull()) {
      tray->setContextMenu(nullptr);
      tray->hide();
      delete tray.data();
    }
    if (!menu.isNull()) {
      delete menu.data();
    }
  });
}

std::optional<TrayAnchorRect> QtDesktopMenuHost::getTrayAnchorRect(NveSurfaceToken,
                                                                   uint32_t trayId) {
  validate_tray_id(trayId);
  return nve::os_modules::run_sync_on_qt_main(impl_->dispatch_gate, [&]() -> std::optional<TrayAnchorRect> {
    std::lock_guard<std::mutex> lock(impl_->mu);
    const auto it = impl_->trays.find(trayId);
    if (it == impl_->trays.end()) {
      throw nve::host::DirectError(NVE_MOD_NOT_FOUND, "tray_id not found");
    }
    if (!it->second.visible || it->second.tray.isNull()) return std::nullopt;
    const QRect g = it->second.tray->geometry();
    if (g.isEmpty()) return std::nullopt;
    return qt_tray_anchor(it->second.tray.data(), /*allow_cursor_fallback=*/false);
  });
}

QMenuBar* QtDesktopMenuHost::app_menu_bar() const noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  return impl_->owned_app_bar.data();
}

QMenuBar* QtDesktopMenuHost::window_menu_bar(uint32_t surface_id) const noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  const auto it = impl_->windows.find(surface_id);
  if (it == impl_->windows.end()) return nullptr;
  return !it->second.external_bar.isNull() ? it->second.external_bar.data() : it->second.owned_bar.data();
}

QAction* QtDesktopMenuHost::action_for_item(uint32_t item_id) const noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  return impl_->find_first_action_locked(item_id);
}

size_t QtDesktopMenuHost::active_popup_count() const {
  std::lock_guard<std::mutex> lock(impl_->mu);
  impl_->prune_popups_locked();
  return impl_->active_popups.size();
}

}  // namespace nve::desktop_menu
