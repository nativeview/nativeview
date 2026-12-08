// Standalone opt-in `nv.segmented_control` Windows `WinNativeViewComponent` + Direct2D
// `WinPaintComponent` plugin (portable state on all OSes + Win32 native HWND).
#pragma once

#include <nv/segmented_control/state.hpp>
#include <nv/segmented_control/windows/paint_component.hpp>
#include <nv/windows/visual_tree.hpp>

#if defined(_WIN32)
#include <windows.h>
#endif

#include <cstddef>
#include <cstdint>
#include <memory>

namespace nv::segmented_control_windows {

/// Creates the `nv.segmented_control` Windows `WinNativeViewComponent` plugin.
[[nodiscard]] std::unique_ptr<nv::win::WinNativeViewComponent> make_segmented_control_native_component();

/// Auto-catalog factory returning both Direct2D paint + Win32 native plugins.
[[nodiscard]] inline nv::win::WinComponentBundle make_segmented_control_component() {
  return {make_segmented_control_paint_component(), make_segmented_control_native_component()};
}

/// Number of live `nv.segmented_control` nodes currently mounted in `tree`'s plugin (0 when absent).
[[nodiscard]] size_t segmented_control_count(const nv::win::NvWinVisualTree& tree) noexcept;

/// Latest `SegmentedControlResolvedState` for mounted node `node_id` (or `nullptr` when absent/unmounted).
[[nodiscard]] const nv::segmented_control::SegmentedControlResolvedState* segmented_control_state(
    const nv::win::NvWinVisualTree& tree, uint32_t node_id) noexcept;

#if defined(_WIN32)
/// Native Win32 `HWND` mounted for `node_id` (or `nullptr` when absent or deferred).
[[nodiscard]] HWND segmented_control_hwnd(const nv::win::NvWinVisualTree& tree, uint32_t node_id) noexcept;
#endif

}  // namespace nv::segmented_control_windows
