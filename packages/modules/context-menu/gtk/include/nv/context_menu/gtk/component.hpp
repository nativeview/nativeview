// Standalone opt-in `nv.context_menu` GTK4 `NativeViewComponent` plugin (`GtkPopoverMenu` / `GMenu`).
#pragma once

#include <nv/gtk/host.hpp>

#include <memory>

namespace nv::context_menu_gtk {

/// Creates the `nv.context_menu` GTK4 `NativeViewComponent` plugin: mounts a child-hosting
/// `GtkFixed` container with secondary-click (`GtkGestureClick` button 3), touch long-press
/// (`GtkGestureLongPress`), and keyboard (`Menu` / `Shift+F10`) triggers presenting a native
/// `GtkPopoverMenu` backed by `GMenu` and `GSimpleActionGroup`.
[[nodiscard]] std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_context_menu_component();

}  // namespace nv::context_menu_gtk
