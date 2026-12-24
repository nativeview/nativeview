// Shared Qt 6 helpers for `nv.context_menu` Widgets and Quick leaves: packed-`Rgba` `QIcon`
// tinting via `QPainter` and `AccessoryTransition` entrance animations + stretched sizing.
#pragma once

#include <nv/context_menu/accessory_layout.hpp>
#include <nv/context_menu/state.hpp>
#include <nv/qt/text.hpp>

#include <QAbstractAnimation>
#include <QColor>
#include <QEasingCurve>
#include <QIcon>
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
#include <optional>
#include <string_view>

namespace nv::context_menu_qt {

[[nodiscard]] inline QColor rgba_to_qcolor(uint32_t packed) noexcept {
  return QColor(static_cast<int>(packed & 0xFFu), static_cast<int>((packed >> 8u) & 0xFFu),
                static_cast<int>((packed >> 16u) & 0xFFu), static_cast<int>((packed >> 24u) & 0xFFu));
}

/// Resolves a theme `QIcon` and tints its pixmaps with `icon_color` (or destructive policy color).
[[nodiscard]] inline QIcon resolve_tinted_menu_icon(std::string_view icon_name, std::optional<uint32_t> icon_color,
                                                    bool destructive, bool dark = false) {
  if (icon_name.empty()) return QIcon{};
  const QIcon base = QIcon::fromTheme(nv::qt::scene_string(icon_name));
  if (base.isNull()) return base;

  std::optional<QColor> tint;
  if (icon_color.has_value()) {
    tint = rgba_to_qcolor(*icon_color);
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

}  // namespace nv::context_menu_qt
