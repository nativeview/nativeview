// Thin Direct-First Hybrid FFI OS module lifecycle alias for `hosts/qt-shell`.
// Zero platform capability logic lives here; implementations live in canonical per-OS leaves.
#pragma once

#include <nve/os_modules/qt_direct_modules_bundle.hpp>

namespace nve::qt {

using NveQtDirectModules = nve::os_modules::QtDirectModulesBundle;

}  // namespace nve::qt
