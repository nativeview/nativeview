// Thin Direct-First Hybrid FFI OS module lifecycle alias for `hosts/qt-shell`.
// Zero platform capability logic lives here; implementations live in canonical per-OS leaves.
#pragma once

#include <nv/os_modules/qt_direct_modules_bundle.hpp>

namespace nv::qt {

using NvQtDirectModules = nv::os_modules::QtDirectModulesBundle;

}  // namespace nv::qt
