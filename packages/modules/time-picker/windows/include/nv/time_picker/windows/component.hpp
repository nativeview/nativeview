// Standalone opt-in `nv.time_picker` Windows `WinNativeViewComponent` + Direct2D fallback
// `WinPaintComponent` plugin (portable state on all OSes + Win32 native `DATETIMEPICK_CLASSW` HWND).
#pragma once

#include <nv/time_picker/state.hpp>
#include <nv/time_picker/windows/paint_component.hpp>
#include <nv/windows/visual_tree.hpp>

#if defined(_WIN32)
#include <windows.h>
#endif

#include <cstddef>
#include <cstdint>
#include <memory>

namespace nv::time_picker_windows {

/// Creates the `nv.time_picker` Windows `WinNativeViewComponent` plugin (Win32 `DATETIMEPICK_CLASSW` HWND).
[[nodiscard]] std::unique_ptr<nv::win::WinNativeViewComponent> make_time_picker_native_component();

/// Auto-catalog factory returning both Direct2D fallback paint + Win32 `DATETIMEPICK_CLASSW` native plugins.
[[nodiscard]] inline nv::win::WinComponentBundle make_time_picker_component() {
  return {make_time_picker_paint_component(), make_time_picker_native_component()};
}

/// Number of live `nv.time_picker` nodes currently mounted in `tree`'s plugin (0 when absent).
[[nodiscard]] size_t time_picker_count(const nv::win::NvWinVisualTree& tree) noexcept;

/// Latest `TimePickerResolvedState` for mounted node `node_id` (or `nullptr` when absent/unmounted).
[[nodiscard]] const nv::time_picker::TimePickerResolvedState* time_picker_state(const nv::win::NvWinVisualTree& tree,
                                                                                uint32_t node_id) noexcept;

#if defined(_WIN32)
/// Native Win32 `DATETIMEPICK_CLASSW` `HWND` mounted for `node_id` (or `nullptr` when absent or deferred).
[[nodiscard]] HWND time_picker_hwnd(const nv::win::NvWinVisualTree& tree, uint32_t node_id) noexcept;
#endif

}  // namespace nv::time_picker_windows
