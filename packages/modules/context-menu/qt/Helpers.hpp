// Shared Qt 6 helpers for `nv.context_menu` Widgets and Quick leaves: packed-`Rgba` `QIcon`
// tinting via `QPainter` and `AccessoryTransition` entrance animations + stretched sizing.
#pragma once

#include "Events.hpp"

#include <nv/context_menu/accessory_layout.hpp>
#include <nv/context_menu/state.hpp>
#include <nv/qt/paint.hpp>
#include <nv/qt/text.hpp>

#include <QAbstractAnimation>
#include <QAction>
#include <QColor>
#include <QEasingCurve>
#include <QIcon>
#include <QMenu>
#include <QPainter>
#include <QParallelAnimationGroup>
#include <QPixmap>
#include <QPoint>
#include <QPointer>
#include <QPropertyAnimation>
#include <QTimer>
#include <QWidget>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <memory>
#include <optional>
#include <string_view>
#include <unordered_set>
#include <vector>

namespace nv::context_menu_qt {

/// Resolves a theme `QIcon` and tints its pixmaps with `icon_color` (or destructive policy color).
[[nodiscard]] inline QIcon resolve_tinted_menu_icon(std::string_view icon_name, std::optional<uint32_t> icon_color,
                                                    bool destructive, bool dark = false) {
  if (icon_name.empty()) return QIcon{};
  const QIcon base = QIcon::fromTheme(nv::qt::scene_string(icon_name));
  if (base.isNull()) return base;

  std::optional<QColor> tint;
  if (icon_color.has_value()) {
    tint = nv::qt::qcolor(*icon_color);
  } else if (destructive) {
    const auto dc = nv::context_menu::policy_destructive_rgba(dark);
    tint = QColor(dc.r(), dc.g(), dc.b(), dc.a());
  }
  if (!tint.has_value()) return base;

  QIcon tinted;
  for (const int sz : {16, 24, 32}) {
    QPixmap pm = base.pixmap(sz, sz);
    if (pm.isNull()) continue;
    QPainter painter(&pm);
    painter.setCompositionMode(QPainter::CompositionMode_SourceIn);
    painter.fillRect(pm.rect(), *tint);
    painter.end();
    tinted.addPixmap(pm);
  }
  return tinted.isNull() ? base : tinted;
}

/// Positions, applies stretched dimensions, and animates a floating accessory `QWidget` popup
/// according to `acc.transition` and `acc.transition_delay_ms`.
inline void show_accessory_popup_animated(QWidget* popup, const nv::context_menu::MenuAccessory& acc,
                                          const nv::context_menu::AccessoryRect& rect,
                                          nv::context_menu::AccessoryEdge resolved_edge, bool rtl) {
  if (popup == nullptr) return;
  const int px = static_cast<int>(std::lround(rect.x));
  const int py = static_cast<int>(std::lround(rect.y));
  const int pw = std::max(1, static_cast<int>(std::lround(rect.width)));
  const int ph = std::max(1, static_cast<int>(std::lround(rect.height)));

  const bool stretched = acc.alignment == nv::context_menu::AccessoryAlignment::StretchTarget ||
                         acc.alignment == nv::context_menu::AccessoryAlignment::StretchScreen;
  if (stretched) {
    popup->setFixedSize(pw, ph);
  }

  if (acc.transition == nv::context_menu::AccessoryTransition::None) {
    popup->setWindowOpacity(1.0);
    popup->setGeometry(px, py, pw, ph);
    popup->show();
    return;
  }

  int dx = 0;
  int dy = 0;
  if (acc.transition == nv::context_menu::AccessoryTransition::Slide) {
    switch (resolved_edge) {
      case nv::context_menu::AccessoryEdge::Bottom:
        dy = -10;
        break;
      case nv::context_menu::AccessoryEdge::Leading:
        dx = rtl ? -10 : 10;
        break;
      case nv::context_menu::AccessoryEdge::Trailing:
        dx = rtl ? 10 : -10;
        break;
      case nv::context_menu::AccessoryEdge::Top:
      case nv::context_menu::AccessoryEdge::Auto:
      default:
        dy = 10;
        break;
    }
  } else if (acc.transition == nv::context_menu::AccessoryTransition::FadeScale) {
    dy = 4;
  }

  const QPoint start_pos(px + dx, py + dy);
  const QPoint final_pos(px, py);
  popup->setWindowOpacity(0.0);
  popup->setGeometry(start_pos.x(), start_pos.y(), pw, ph);
  popup->show();

  const int duration_ms = (acc.transition == nv::context_menu::AccessoryTransition::Fade) ? 180 : 200;
  auto* group = new QParallelAnimationGroup(popup);
  auto* opacity_anim = new QPropertyAnimation(popup, "windowOpacity", group);
  opacity_anim->setDuration(duration_ms);
  opacity_anim->setStartValue(0.0);
  opacity_anim->setEndValue(1.0);
  opacity_anim->setEasingCurve(QEasingCurve::OutCubic);
  group->addAnimation(opacity_anim);

  if (dx != 0 || dy != 0) {
    auto* pos_anim = new QPropertyAnimation(popup, "pos", group);
    pos_anim->setDuration(duration_ms);
    pos_anim->setStartValue(start_pos);
    pos_anim->setEndValue(final_pos);
    pos_anim->setEasingCurve(QEasingCurve::OutCubic);
    group->addAnimation(pos_anim);
  }

  const int delay_ms = static_cast<int>(
      std::min<uint32_t>(acc.transition_delay_ms, nv::context_menu::kMaxTransitionDelayMs));
  if (delay_ms > 0) {
    const QPointer<QWidget> safe_popup(popup);
    const QPointer<QParallelAnimationGroup> safe_group(group);
    QTimer::singleShot(delay_ms, popup, [safe_popup, safe_group]() {
      if (!safe_popup.isNull() && !safe_group.isNull()) {
        safe_group->start(QAbstractAnimation::DeleteWhenStopped);
      }
    });
  } else {
    group->start(QAbstractAnimation::DeleteWhenStopped);
  }
}

/// Recursively populates `menu` from `items` for both Qt Widgets and Qt Quick context menu leaves.
template <class Entry>
inline void populate_context_qmenu(const std::shared_ptr<Entry>& entry, QMenu* menu,
                                   const std::vector<nv::context_menu::MenuItem>& items, bool emit_deferred,
                                   size_t depth, std::unordered_set<uint32_t>& visited,
                                   bool wrap_inline_separators) {
  if (!entry || depth > nv::context_menu::kMaxDepth) return;
  const std::weak_ptr<Entry> weak = entry;
  for (const auto& it : items) {
    if (it.kind == nv::context_menu::kElementSeparator) {
      menu->addSeparator();
    } else if (it.kind == nv::context_menu::kElementDeferred) {
      if (visited.contains(it.id)) continue;
      if (const auto* resolved = entry->state.deferred.find(it.id)) {
        visited.insert(it.id);
        populate_context_qmenu(entry, menu, *resolved, false, depth + 1u, visited, wrap_inline_separators);
        visited.erase(it.id);
      } else {
        QAction* loading = menu->addAction(QStringLiteral("Loading\u2026"));
        loading->setEnabled(false);
        if (emit_deferred) dispatch_menu_event(*entry, NV_CONTEXT_MENU_EVENT_DEFERRED_REQUEST, it.id);
      }
    } else if (it.kind == nv::context_menu::kElementAction) {
      if (it.is_hidden()) continue;
      QString title = nv::qt::scene_string(it.title);
      if (it.state == nv::context_menu::MenuItemState::Mixed) title = QStringLiteral("\u2212 ") + title;
      QAction* act = menu->addAction(title);
      act->setEnabled(!it.is_disabled());
      if (it.state == nv::context_menu::MenuItemState::On) {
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
        if (!it.title.empty()) {
          menu->addSection(nv::qt::scene_string(it.title));
        } else if (wrap_inline_separators) {
          menu->addSeparator();
        }
        populate_context_qmenu(entry, menu, it.children, emit_deferred, depth + 1u, visited, wrap_inline_separators);
        if (wrap_inline_separators) menu->addSeparator();
      } else {
        QMenu* sub = menu->addMenu(nv::qt::scene_string(it.title));
        if (!it.icon.empty()) {
          const QIcon ic = resolve_tinted_menu_icon(it.icon, it.icon_color, it.is_destructive());
          if (!ic.isNull()) sub->setIcon(ic);
        }
        populate_context_qmenu(entry, sub, it.children, emit_deferred, depth + 1u, visited, wrap_inline_separators);
      }
    }
  }
}

}  // namespace nv::context_menu_qt
