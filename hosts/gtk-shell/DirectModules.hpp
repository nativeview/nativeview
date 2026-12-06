// Thin Direct-First Hybrid FFI OS module lifecycle alias for `hosts/gtk-shell`.
// Zero platform capability logic lives here; implementations live in canonical per-OS leaves.
#pragma once

#include <nv/os_modules/gtk_direct_modules_bundle.hpp>

namespace nv::gtk {

using NvGtkDirectModules = nv::os_modules::GtkDirectModulesBundle;

}  // namespace nv::gtk
