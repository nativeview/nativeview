// Standalone opt-in `nv.select` Windows `WinNativeViewComponent` + Direct2D fallback
// `WinPaintComponent` plugin (portable state on all OSes + Win32 native `WC_COMBOBOXW` HWND).
#pragma once

#include <nv/select/state.hpp>
#include <nv/select/windows/paint_component.hpp>
#include <nv/windows/visual_tree.hpp>

#if defined(_WIN32)
#include <windows.h>
#endif

#include <cstddef>
#include <cstdint>
#include <memory>

namespace nv::select_windows {

/// Creates the `nv.select` Windows `WinNativeViewComponent` plugin (Win32 `WC_COMBOBOXW` HWND).
[[nodiscard]] std::unique_ptr<nv::win::WinNativeViewComponent> make_select_native_component();

/// Auto-catalog factory returning both Direct2D fallback paint + Win32 `WC_COMBOBOXW` native plugins.
[[nodiscard]] inline nv::win::WinComponentBundle make_select_component() {
  return {make_select_paint_component(), make_select_native_component()};
}

/// Number of live `nv.select` nodes currently mounted in `tree`'s plugin (0 when absent).
[[nodiscard]] size_t select_count(const nv::win::NvWinVisualTree& tree) noexcept;

/// Latest `SelectResolvedState` for mounted node `node_id` (or `nullptr` when absent/unmounted).
[[nodiscard]] const nv::select::SelectResolvedState* select_state(const nv::win::NvWinVisualTree& tree,
                                                                  uint32_t node_id) noexcept;

#if defined(_WIN32)
/// Native Win32 `WC_COMBOBOXW` `HWND` mounted for `node_id` (or `nullptr` when absent or deferred).
[[nodiscard]] HWND select_hwnd(const nv::win::NvWinVisualTree& tree, uint32_t node_id) noexcept;
#endif

}  // namespace nv::select_windows
