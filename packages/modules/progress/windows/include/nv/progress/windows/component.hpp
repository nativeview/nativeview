// Standalone opt-in `nv.progress` Windows `WinNativeViewComponent` + Direct2D fallback
// `WinPaintComponent` plugin (portable state on all OSes + Win32 `PROGRESS_CLASSW` HWND).
#pragma once

#include <nv/progress/windows/paint_component.hpp>
#include <nv/windows/visual_tree.hpp>

#include <nv/progress/state.hpp>

#if defined(_WIN32)
#include <windows.h>
#endif

#include <cstddef>
#include <cstdint>
#include <memory>

namespace nv::progress_windows {

/// Creates the `nv.progress` Windows `WinNativeViewComponent` plugin (Win32 `PROGRESS_CLASSW` HWND).
[[nodiscard]] std::unique_ptr<nv::win::WinNativeViewComponent> make_progress_native_component();

/// Auto-catalog factory returning both Direct2D fallback paint + Win32 `PROGRESS_CLASSW` native plugins.
[[nodiscard]] inline nv::win::WinComponentBundle make_progress_component() {
  return {make_progress_paint_component(), make_progress_native_component()};
}

/// Number of live `nv.progress` nodes currently mounted in `tree`'s plugin (0 when absent).
[[nodiscard]] size_t progress_count(const nv::win::NvWinVisualTree& tree) noexcept;

/// Latest `ProgressResolvedState` for mounted node `node_id` (or `nullptr` when absent/unmounted).
[[nodiscard]] const nv::progress::ProgressResolvedState* progress_state(const nv::win::NvWinVisualTree& tree,
                                                                        uint32_t node_id) noexcept;

#if defined(_WIN32)
/// Native Win32 `PROGRESS_CLASSW` `HWND` mounted for `node_id` (or `nullptr` when absent or deferred).
[[nodiscard]] HWND progress_hwnd(const nv::win::NvWinVisualTree& tree, uint32_t node_id) noexcept;
#endif

}  // namespace nv::progress_windows
