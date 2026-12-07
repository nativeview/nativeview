// Standalone opt-in `nv.checkbox` Windows `WinNativeViewComponent` + Direct2D fallback
// `WinPaintComponent` plugin (portable state on all OSes + Win32 native `BUTTON` `BS_3STATE` HWND).
#pragma once

#include <nv/checkbox/state.hpp>
#include <nv/checkbox/windows/paint_component.hpp>
#include <nv/windows/visual_tree.hpp>

#if defined(_WIN32)
#include <windows.h>
#endif

#include <cstddef>
#include <cstdint>
#include <memory>

namespace nv::checkbox_windows {

/// Creates the `nv.checkbox` Windows `WinNativeViewComponent` plugin (Win32 `BUTTON` `BS_3STATE` HWND).
[[nodiscard]] std::unique_ptr<nv::win::WinNativeViewComponent> make_checkbox_native_component();

/// Auto-catalog factory returning both Direct2D fallback paint + Win32 `BUTTON` native plugins.
[[nodiscard]] inline nv::win::WinComponentBundle make_checkbox_component() {
  return {make_checkbox_paint_component(), make_checkbox_native_component()};
}

/// Number of live `nv.checkbox` nodes currently mounted in `tree`'s plugin (0 when absent).
[[nodiscard]] size_t checkbox_count(const nv::win::NvWinVisualTree& tree) noexcept;

/// Latest `CheckboxResolvedState` for mounted node `node_id` (or `nullptr` when absent/unmounted).
[[nodiscard]] const nv::checkbox::CheckboxResolvedState* checkbox_state(const nv::win::NvWinVisualTree& tree,
                                                                        uint32_t node_id) noexcept;

#if defined(_WIN32)
/// Native Win32 `BUTTON` `HWND` mounted for `node_id` (or `nullptr` when absent or deferred).
[[nodiscard]] HWND checkbox_hwnd(const nv::win::NvWinVisualTree& tree, uint32_t node_id) noexcept;
#endif

}  // namespace nv::checkbox_windows
