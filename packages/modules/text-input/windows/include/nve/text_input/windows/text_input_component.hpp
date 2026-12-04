// Standalone opt-in `nve.text_input` Windows `WinNativeViewComponent` plugin (portable snapshot
// state on all OSes + Win32 native `EDIT` / IME / UIA child-HWND management on Windows).
#pragma once

#include "NveWinVisualTree.hpp"

#include <nve/text_input/text_input_state.hpp>

#if defined(_WIN32)
#include <windows.h>
#endif

#include <cstddef>
#include <cstdint>
#include <memory>
#include <string>

namespace nve::text_input_windows {

/// Creates the `nve.text_input` Windows offscreen/fallback `WinPaintComponent` plugin.
[[nodiscard]] std::unique_ptr<nve::win::WinPaintComponent> make_text_input_paint_component();

/// Creates the `nve.text_input` Windows `WinNativeViewComponent` plugin.
[[nodiscard]] std::unique_ptr<nve::win::WinNativeViewComponent> make_text_input_native_component();

/// Auto-catalog factory returning both Direct2D offscreen paint + Win32 `EDIT` native plugins.
[[nodiscard]] inline nve::win::WinComponentBundle make_text_input_component() {
  return {make_text_input_paint_component(), make_text_input_native_component()};
}

/// Number of live `nve.text_input` nodes currently mounted in `tree`'s plugin (0 when absent).
[[nodiscard]] size_t text_input_count(const nve::win::NveWinVisualTree& tree) noexcept;

/// Latest `TextInputSnapshot` for mounted node `node_id` (or `nullptr` when absent/unmounted).
[[nodiscard]] const nve::text_input::TextInputSnapshot* text_input_snapshot(
    const nve::win::NveWinVisualTree& tree, uint32_t node_id) noexcept;

#if defined(_WIN32)
/// Native Win32 `EDIT` `HWND` mounted for `node_id` (or `nullptr` when absent).
[[nodiscard]] HWND control_for_node(const nve::win::NveWinVisualTree& tree, uint32_t node_id) noexcept;

/// Reads `control`'s current text as `\n`-normalized UTF-8 (`\r` stripped).
[[nodiscard]] std::string control_text(HWND control);
#endif

}  // namespace nve::text_input_windows
