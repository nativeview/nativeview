// Standalone opt-in `nv.context_menu` Windows `WinNativeViewComponent` plugin (`TrackPopupMenuEx`).
#pragma once

#include <nv/windows/component.hpp>

#include <memory>

namespace nv::context_menu_windows {

/// Creates the Windows `nv.context_menu` native component plugin presenting Win32 popup menus via
/// `CreatePopupMenu` + `TrackPopupMenuEx` on `WM_CONTEXTMENU` and `WinA11yActionKind::ShowContextMenu`.
[[nodiscard]] std::unique_ptr<nv::win::WinNativeViewComponent> make_context_menu_native_component();

/// Auto-catalog bundle factory for `NvWinHost::register_component`.
[[nodiscard]] inline nv::win::WinComponentBundle make_context_menu_component() {
  return {nullptr, make_context_menu_native_component()};
}

}  // namespace nv::context_menu_windows
