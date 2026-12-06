// Windows `nv.native_component` leaf: register a child-`HWND` factory per React Native component
// name. `create(parent_hwnd, props, emit)` returns a `WS_CHILD` window of `parent_hwnd`; this leaf
// places it on the node's frame every sync and destroys it on unmount.
//
//   nv::native_component_windows::registry().add("RCTSwitch", std::make_shared<MySwitchFactory>());
//   host.register_component(nv::native_component_windows::make_native_component());
#pragma once

#include "NvWinVisualTree.hpp"

#include <nv/native_component/native_component.hpp>

#include <memory>

namespace nv::native_component_windows {

/// Factory of one component name; `Parent` is the host window's `HWND`.
using Factory = nv::native_component::Factory<nv::win::WinNativeViewHandle, void*>;

[[nodiscard]] inline nv::native_component::Registry<nv::win::WinNativeViewHandle, void*>& registry() {
  return nv::native_component::registry<nv::win::WinNativeViewHandle, void*>();
}

/// Creates the `nv.native_component` Windows `NativeViewComponent` (+ `WinNativeChildHook`).
[[nodiscard]] std::unique_ptr<nv::win::WinNativeViewComponent> make_native_component();

}  // namespace nv::native_component_windows
