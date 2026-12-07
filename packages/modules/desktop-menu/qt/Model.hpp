// Internal Qt menu population and tray-icon/anchor conversion helpers for `Core.cpp`.
#pragma once

#include <cstdint>
#include <memory>
#include <string>
#include <string_view>
#include <type_traits>
#include <unordered_map>
#include <vector>

#include <QAction>
#include <QActionGroup>
#include <QCursor>
#include <QGuiApplication>
#include <QIcon>
#include <QImage>
#include <QKeySequence>
#include <QMenu>
#include <QPixmap>
#include <QPointer>
#include <QScreen>
#include <QSystemTrayIcon>

#include <nv/desktop_menu/common.hpp>

namespace nv::desktop_menu::qt_detail {

inline QString qstr(std::string_view sv) {
  return QString::fromUtf8(sv.data(), static_cast<qsizetype>(sv.size()));
}

inline QKeySequence qt_shortcut(std::string_view spec) {
  const auto parsed = parse_accelerator(spec);
  if (!parsed.has_value()) return QKeySequence();
  return QKeySequence::fromString(qstr(format_accelerator_qt(*parsed)), QKeySequence::PortableText);
}

inline QAction::MenuRole qt_menu_role(nv::hybrid::PredefinedMenuRole role) {
  switch (role) {
    case nv::hybrid::PredefinedMenuRole::About: return QAction::AboutRole;
    case nv::hybrid::PredefinedMenuRole::Quit: return QAction::QuitRole;
    default: return QAction::NoRole;
  }
}

inline QIcon qt_icon_from_frames(const std::vector<nv::hybrid::TrayIconFrame>& frames,
                                 bool is_template) {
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

inline nv::hybrid::TrayAnchorRect qt_tray_anchor(const QSystemTrayIcon* tray,
                                                 bool allow_cursor_fallback) {
  nv::hybrid::TrayAnchorRect out{};
  out.scaleFactor = 1.0f;
  out.barEdge = nv::hybrid::BarEdge::Top;
  const QRect g = tray ? tray->geometry() : QRect();
  QPoint sample = g.isEmpty() ? QCursor::pos() : g.center();
  QScreen* screen = QGuiApplication::screenAt(sample);
  if (screen == nullptr) screen = QGuiApplication::primaryScreen();
  if (screen != nullptr) {
    out.scaleFactor = static_cast<float>(screen->devicePixelRatio());
    const QRect sg = screen->geometry();
    if (sample.y() > sg.y() + sg.height() / 2) out.barEdge = nv::hybrid::BarEdge::Bottom;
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

inline void clear_radio_groups_on_main(std::vector<QPointer<QActionGroup>>& groups) noexcept {
  for (auto& g : groups) {
    if (!g.isNull()) delete g.data();
  }
  groups.clear();
}

template <typename RootContainer>
inline void populate_qt_menu_on_main(RootContainer* root,
                                     const std::shared_ptr<SinkGuard>& sink_guard,
                                     const std::vector<nv::hybrid::MenuItemSpec>& items,
                                     nv::hybrid::MenuEventSource source, uint32_t surface_id,
                                     std::unordered_map<uint32_t, QPointer<QAction>>& out_actions,
                                     std::vector<QPointer<QActionGroup>>& out_radio_groups,
                                     NvSurfaceToken surface_override = NvSurfaceToken{0u, 0u}) {
  using nv::hybrid::MenuItemKind;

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
        throw nv::host::DirectError(NV_MOD_INVALID_ARG, "missing parent submenu");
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
    // Captures only shared `SinkGuard` — never raw `Impl*` or raw `NvDirectEventSink`.
    QObject::connect(act, &QAction::triggered, act,
                     [guard, source, surface_id, id, surface_override](bool) {
                       (void)guard->emit_menu_action(source, surface_id, id, surface_override);
                     });
    out_actions.emplace(spec.id, QPointer<QAction>(act));
  }
}

}  // namespace nv::desktop_menu::qt_detail
