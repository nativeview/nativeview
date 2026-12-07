// Standalone opt-in `nv.toggle` Windows `WinNativeViewComponent` + Direct2D fallback
// `WinPaintComponent` plugin (portable state on all OSes + Win32 native `BUTTON` checkbox HWND).
#pragma once

#include <nv/toggle/windows/paint_component.hpp>
#include <nv/windows/visual_tree.hpp>

#include <nv/toggle/state.hpp>

#if defined(_WIN32)
#include <windows.h>
#endif

#include <cstddef>
#include <cstdint>
#include <memory>

namespace nv::toggle_windows {

/// Creates the `nv.toggle` Windows `WinNativeViewComponent` plugin (Win32 `BUTTON` checkbox HWND).
[[nodiscard]] std::unique_ptr<nv::win::WinNativeViewComponent> make_toggle_native_component();

/// Auto-catalog factory returning both Direct2D fallback paint + Win32 `BUTTON` native plugins.
[[nodiscard]] inline nv::win::WinComponentBundle make_toggle_component() {
  return {make_toggle_paint_component(), make_toggle_native_component()};
}

/// Number of live `nv.toggle` nodes currently mounted in `tree`'s plugin (0 when absent).
[[nodiscard]] size_t toggle_count(const nv::win::NvWinVisualTree& tree) noexcept;

/// Latest `ToggleResolvedState` for mounted node `node_id` (or `nullptr` when absent/unmounted).
[[nodiscard]] const nv::toggle::ToggleResolvedState* toggle_state(const nv::win::NvWinVisualTree& tree,
                                                                  uint32_t node_id) noexcept;

#if defined(_WIN32)
/// Native Win32 `BUTTON` `HWND` mounted for `node_id` (or `nullptr` when absent or deferred).
[[nodiscard]] HWND toggle_hwnd(const nv::win::NvWinVisualTree& tree, uint32_t node_id) noexcept;
#endif

}  // namespace nv::toggle_windows
