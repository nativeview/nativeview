#pragma once

#include <QApplication>
#include <QStyle>
#include <QStyleHints>
#if QT_VERSION >= QT_VERSION_CHECK(6, 12, 0)
#include <QAccessibilityHints>
#endif

namespace nv::qt {

inline bool query_reduced_motion(const QStyleHints* hints) {
#if QT_VERSION >= QT_VERSION_CHECK(6, 12, 0)
  if (hints != nullptr) {
    if (const QAccessibilityHints* a11y = hints->accessibility(); a11y != nullptr) {
      return a11y->motionPreference() == Qt::MotionPreference::ReducedMotion;
    }
  }
#else
  (void)hints;
#endif
  const QStyle* style = QApplication::style();
  return style != nullptr && style->styleHint(QStyle::SH_Widget_Animation_Duration) == 0;
}

}  // namespace nv::qt
