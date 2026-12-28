// Standalone opt-in `nv.text_input` Windows `WinNativeViewComponent` plugin (portable snapshot
// state on all OSes + Win32 native `EDIT` / IME / UIA child-HWND management on Windows).
#pragma once

#include <nv/windows/visual_tree.hpp>

#include <nv/text_input/state.hpp>

#if defined(_WIN32)
#include <windows.h>
#endif

#include <cstddef>
#include <cstdint>
#include <memory>
#include <string>

namespace nv::text_input_windows {

/// Creates the `nv.text_input` Windows offscreen/fallback `WinPaintComponent` plugin.
[[nodiscard]] std::unique_ptr<nv::win::WinPaintComponent> make_text_input_paint_component();

/// Creates the `nv.text_input` Windows `WinNativeViewComponent` plugin.
[[nodiscard]] std::unique_ptr<nv::win::WinNativeViewComponent> make_text_input_native_component();

/// Auto-catalog factory returning both Direct2D offscreen paint + Win32 `EDIT` native plugins.
[[nodiscard]] inline nv::win::WinComponentBundle make_text_input_component() {
  return {make_text_input_paint_component(), make_text_input_native_component()};
}

/// Number of live `nv.text_input` nodes currently mounted in `tree`'s plugin (0 when absent).
[[nodiscard]] size_t text_input_count(const nv::win::NvWinVisualTree& tree) noexcept;

/// Latest `TextInputSnapshot` for mounted node `node_id` (or `nullptr` when absent/unmounted).
[[nodiscard]] const nv::text_input::TextInputSnapshot* text_input_snapshot(
    const nv::win::NvWinVisualTree& tree, uint32_t node_id) noexcept;

/// Latest decoded `nv.res.text_input_spans` for mounted node `node_id` (or `nullptr` when absent/secure).
[[nodiscard]] const nv::text_input::DecodedTextInputSpans* text_input_spans(
    const nv::win::NvWinVisualTree& tree, uint32_t node_id) noexcept;

#if defined(_WIN32)
/// Native Win32 `EDIT` `HWND` mounted for `node_id` (or `nullptr` when absent).
[[nodiscard]] HWND control_for_node(const nv::win::NvWinVisualTree& tree, uint32_t node_id) noexcept;

/// Reads `control`'s current text as `\n`-normalized UTF-8 (`\r` stripped).
[[nodiscard]] std::string control_text(HWND control);

/// Returns the UTF-16 code-unit start index of the final native Uniscribe cluster in `text[0..len)`.
[[nodiscard]] size_t win32_final_cluster_start(const wchar_t* text, size_t len);
#endif

}  // namespace nv::text_input_windows
