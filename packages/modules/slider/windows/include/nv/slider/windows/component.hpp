// Standalone opt-in `nv.slider` Windows `WinNativeViewComponent` + Direct2D fallback
// `WinPaintComponent` plugin (portable state on all OSes + Win32 native `TRACKBAR_CLASSW` HWND).
#pragma once

#include <nv/slider/state.hpp>
#include <nv/slider/windows/paint_component.hpp>
#include <nv/windows/visual_tree.hpp>

#if defined(_WIN32)
#include <windows.h>
#endif

#include <cstddef>
#include <cstdint>
#include <memory>

namespace nv::slider_windows {

/// Creates the `nv.slider` Windows `WinNativeViewComponent` plugin (Win32 `TRACKBAR_CLASSW` HWND).
[[nodiscard]] std::unique_ptr<nv::win::WinNativeViewComponent> make_slider_native_component();

/// Auto-catalog factory returning both Direct2D fallback paint + Win32 `TRACKBAR_CLASSW` native plugins.
[[nodiscard]] inline nv::win::WinComponentBundle make_slider_component() {
  return {make_slider_paint_component(), make_slider_native_component()};
}

/// Number of live `nv.slider` nodes currently mounted in `tree`'s plugin (0 when absent).
[[nodiscard]] size_t slider_count(const nv::win::NvWinVisualTree& tree) noexcept;

/// Latest `SliderResolvedState` for mounted node `node_id` (or `nullptr` when absent/unmounted).
[[nodiscard]] const nv::slider::SliderResolvedState* slider_state(const nv::win::NvWinVisualTree& tree,
                                                                  uint32_t node_id) noexcept;

#if defined(_WIN32)
/// Native Win32 `TRACKBAR_CLASSW` `HWND` mounted for `node_id` (or `nullptr` when absent or deferred).
[[nodiscard]] HWND slider_hwnd(const nv::win::NvWinVisualTree& tree, uint32_t node_id) noexcept;
#endif

}  // namespace nv::slider_windows
