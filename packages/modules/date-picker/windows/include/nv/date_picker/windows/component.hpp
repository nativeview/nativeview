// Standalone opt-in `nv.date_picker` Windows `WinNativeViewComponent` + Direct2D fallback
// `WinPaintComponent` plugin (portable state on all OSes + Win32 native `DATETIMEPICK_CLASSW` HWND).
#pragma once

#include <nv/date_picker/state.hpp>
#include <nv/date_picker/windows/paint_component.hpp>
#include <nv/windows/visual_tree.hpp>

#if defined(_WIN32)
#include <windows.h>
#endif

#include <cstddef>
#include <cstdint>
#include <memory>

namespace nv::date_picker_windows {

/// Creates the `nv.date_picker` Windows `WinNativeViewComponent` plugin (Win32 `DATETIMEPICK_CLASSW` HWND).
[[nodiscard]] std::unique_ptr<nv::win::WinNativeViewComponent> make_date_picker_native_component();

/// Auto-catalog factory returning both Direct2D fallback paint + Win32 `DATETIMEPICK_CLASSW` native plugins.
[[nodiscard]] inline nv::win::WinComponentBundle make_date_picker_component() {
  return {make_date_picker_paint_component(), make_date_picker_native_component()};
}

/// Number of live `nv.date_picker` nodes currently mounted in `tree`'s plugin (0 when absent).
[[nodiscard]] size_t date_picker_count(const nv::win::NvWinVisualTree& tree) noexcept;

/// Latest `DatePickerResolvedState` for mounted node `node_id` (or `nullptr` when absent/unmounted).
[[nodiscard]] const nv::date_picker::DatePickerResolvedState* date_picker_state(const nv::win::NvWinVisualTree& tree,
                                                                                uint32_t node_id) noexcept;

#if defined(_WIN32)
/// Native Win32 `DATETIMEPICK_CLASSW` `HWND` mounted for `node_id` (or `nullptr` when absent or deferred).
[[nodiscard]] HWND date_picker_hwnd(const nv::win::NvWinVisualTree& tree, uint32_t node_id) noexcept;
#endif

}  // namespace nv::date_picker_windows
