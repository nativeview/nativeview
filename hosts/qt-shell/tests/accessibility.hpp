// Switches accessibility on for tests that count its events.
#pragma once

#include <QtGui/qaccessible.h>
#include <QtCore/qtversionchecks.h>

#if QT_VERSION < QT_VERSION_CHECK(6, 10, 0)
#include <QtGui/private/qguiapplication_p.h>
#include <qpa/qplatformaccessibility.h>
#include <qpa/qplatformintegration.h>
#endif

namespace nv::qt::test {

inline void set_accessibility_active(bool active) {
#if QT_VERSION < QT_VERSION_CHECK(6, 10, 0)
  // Before Qt 6.10 `QAccessible::setActive` only tells its observers; `isActive` asks the platform.
  QGuiApplicationPrivate::platformIntegration()->accessibility()->setActive(active);
#endif
  QAccessible::setActive(active);
}

}  // namespace nv::qt::test
