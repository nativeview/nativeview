// Standalone opt-in `nv.color_picker` Windows `WinNativeViewComponent` + Direct2D
// `WinPaintComponent` plugin (portable state on all OSes + Win32 swatch button & `ChooseColorW`).
#pragma once

#include <nv/color_picker/state.hpp>
#include <nv/color_picker/windows/paint_component.hpp>
#include <nv/windows/visual_tree.hpp>

#if defined(_WIN32)
#include <windows.h>
#endif

#include <cstddef>
#include <cstdint>
#include <memory>

namespace nv::color_picker_windows {

/// Creates the `nv.color_picker` Windows `WinNativeViewComponent` plugin.
[[nodiscard]] std::unique_ptr<nv::win::WinNativeViewComponent> make_color_picker_native_component();

/// Auto-catalog factory returning both Direct2D paint + Win32 native plugins.
[[nodiscard]] inline nv::win::WinComponentBundle make_color_picker_component() {
  return {make_color_picker_paint_component(), make_color_picker_native_component()};
}

/// Number of live `nv.color_picker` nodes currently mounted in `tree`'s plugin (0 when absent).
[[nodiscard]] size_t color_picker_count(const nv::win::NvWinVisualTree& tree) noexcept;

/// Latest `ColorPickerResolvedState` for mounted node `node_id` (or `nullptr` when absent/unmounted).
[[nodiscard]] const nv::color_picker::ColorPickerResolvedState* color_picker_state(
    const nv::win::NvWinVisualTree& tree, uint32_t node_id) noexcept;

#if defined(_WIN32)
/// Native Win32 swatch button `HWND` mounted for `node_id` (or `nullptr` when absent or deferred).
[[nodiscard]] HWND color_picker_hwnd(const nv::win::NvWinVisualTree& tree, uint32_t node_id) noexcept;
#endif

}  // namespace nv::color_picker_windows
