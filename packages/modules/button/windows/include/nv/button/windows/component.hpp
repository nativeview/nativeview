// Standalone opt-in `nv.button` and `nv.pressable` Windows `WinNativeViewComponent` + Direct2D
// fallback `WinPaintComponent` plugins (portable state on all OSes + Win32 native `BUTTON` HWND
// for `nv.button` on Windows).
#pragma once

#include <nv/windows/visual_tree.hpp>

#include <nv/button/state.hpp>

#if defined(_WIN32)
#include <windows.h>
#endif

#include <cstddef>
#include <cstdint>
#include <memory>
#include <vector>

namespace nv::button_windows {

/// Creates the `nv.button` Windows offscreen/fallback Direct2D `WinPaintComponent` plugin.
[[nodiscard]] std::unique_ptr<nv::win::WinPaintComponent> make_button_paint_component();

/// Creates the `nv.button` Windows `WinNativeViewComponent` plugin (Win32 `BUTTON` child HWND).
[[nodiscard]] std::unique_ptr<nv::win::WinNativeViewComponent> make_button_native_component();

/// Creates the `nv.pressable` Windows `WinNativeViewComponent` plugin (unstyled D2D child-hosting
/// semantics, disabled/loading pointer & keyboard suppression, focusability, and UIA click hook).
[[nodiscard]] std::unique_ptr<nv::win::WinNativeViewComponent> make_pressable_native_component();

/// Bundle returning Direct2D fallback paint + Win32 `BUTTON` native plugins for `nv.button`.
[[nodiscard]] inline nv::win::WinComponentBundle make_button_component() {
  return {make_button_paint_component(), make_button_native_component()};
}

/// Bundle returning the `nv.pressable` native plugin.
[[nodiscard]] inline nv::win::WinComponentBundle make_pressable_component() {
  return {nullptr, make_pressable_native_component()};
}

/// Auto-catalog factory returning both `nv.button` and `nv.pressable` Windows component bundles.
[[nodiscard]] inline std::vector<nv::win::WinComponentBundle> make_button_components() {
  std::vector<nv::win::WinComponentBundle> out;
  out.reserve(2u);
  out.push_back(make_button_component());
  out.push_back(make_pressable_component());
  return out;
}

/// Number of live `nv.button` nodes currently mounted in `tree`'s plugin (0 when absent).
[[nodiscard]] size_t button_count(const nv::win::NvWinVisualTree& tree) noexcept;

/// Latest `ButtonResolvedState` for mounted node `node_id` (or `nullptr` when absent/unmounted).
[[nodiscard]] const nv::button::ButtonResolvedState* button_state(const nv::win::NvWinVisualTree& tree,
                                                                  uint32_t node_id) noexcept;

/// Number of live `nv.pressable` nodes currently mounted in `tree`'s plugin (0 when absent).
[[nodiscard]] size_t pressable_count(const nv::win::NvWinVisualTree& tree) noexcept;

/// Latest `PressableState` for mounted node `node_id` (or `nullptr` when absent/unmounted).
[[nodiscard]] const nv::button::PressableState* pressable_state(const nv::win::NvWinVisualTree& tree,
                                                                uint32_t node_id) noexcept;

#if defined(_WIN32)
/// Native Win32 `BUTTON` `HWND` mounted for `node_id` (or `nullptr` when absent or deferred).
[[nodiscard]] HWND button_hwnd(const nv::win::NvWinVisualTree& tree, uint32_t node_id) noexcept;
#endif

}  // namespace nv::button_windows
