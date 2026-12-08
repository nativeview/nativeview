// Standalone opt-in `nv.stepper` Windows `WinNativeViewComponent` + Direct2D fallback
// `WinPaintComponent` plugin (portable state on all OSes + Win32 native split `BUTTON` pair HWND).
#pragma once

#include <nv/stepper/state.hpp>
#include <nv/stepper/windows/paint_component.hpp>
#include <nv/windows/visual_tree.hpp>

#if defined(_WIN32)
#include <windows.h>
#endif

#include <cstddef>
#include <cstdint>
#include <memory>

namespace nv::stepper_windows {

/// Creates the `nv.stepper` Windows `WinNativeViewComponent` plugin (Win32 split `−`/`+` `BUTTON` HWND).
[[nodiscard]] std::unique_ptr<nv::win::WinNativeViewComponent> make_stepper_native_component();

/// Auto-catalog factory returning both Direct2D fallback paint + Win32 native stepper plugins.
[[nodiscard]] inline nv::win::WinComponentBundle make_stepper_component() {
  return {make_stepper_paint_component(), make_stepper_native_component()};
}

/// Number of live `nv.stepper` nodes currently mounted in `tree`'s plugin (0 when absent).
[[nodiscard]] size_t stepper_count(const nv::win::NvWinVisualTree& tree) noexcept;

/// Latest `StepperResolvedState` for mounted node `node_id` (or `nullptr` when absent/unmounted).
[[nodiscard]] const nv::stepper::StepperResolvedState* stepper_state(const nv::win::NvWinVisualTree& tree,
                                                                     uint32_t node_id) noexcept;

#if defined(_WIN32)
/// Native Win32 stepper container `HWND` mounted for `node_id` (or `nullptr` when absent or deferred).
[[nodiscard]] HWND stepper_hwnd(const nv::win::NvWinVisualTree& tree, uint32_t node_id) noexcept;
#endif

}  // namespace nv::stepper_windows
