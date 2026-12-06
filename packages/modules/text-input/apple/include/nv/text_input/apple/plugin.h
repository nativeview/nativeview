#pragma once

#import <nv/apple/table_plugin.h>
#import <nv/text_input/apple/hints.h>

#include <cstdint>
#include <memory>
#include <optional>
#include <string_view>

#ifdef __cplusplus
namespace nv::text_input::apple {

/// Decoded `nv.text_input` + interaction/disabled properties applied to a native Apple input view.
struct TextInputProps {
  std::string_view value;
  std::string_view placeholder;
  bool secure_text_entry{false};
  bool multiline{false};
  bool read_only{false};
  bool disabled{false};
  uint8_t input_kind{NV_INPUT_KIND_TEXT};
  uint8_t input_mode{NV_INPUT_MODE_TEXT};
  std::optional<uint8_t> autofill{std::nullopt};
  uint32_t max_length{0u};
};

/// `YES` while a native text input (`NSTextField`/`UITextField`/`UITextView`) has active IME composition.
BOOL is_text_input_composing_ime(NvPlatformView *_Nullable view);

/// Writes `text` into a native text input while preserving and clamping its caret/selection.
void write_text_input_preserving_selection(NvPlatformView *_Nullable view, NSString *_Nonnull text);

/// Applies placeholder, secure entry, multiline, read-only, enabled, autofill/keyboard hints, and
/// optional IME-safe text write onto a native Apple text input view.
void apply_text_input_props(NvPlatformView *_Nullable view, const TextInputProps &props, bool apply_text = true);

/// Returns an opt-in `NativeViewComponent` realizing `nv.text_input` (`NV_TABLE_TEXT_INPUT_DESC`)
/// with `NvInputTextField` / `NvSecureInputTextField` on macOS and `NvIosTextField` /
/// `NvIosTextView` on UIKit, controlled-text echo suppression (`nv::text_input::ControlledText`),
/// IME composition lifecycle, autofill/inputMode hints, and focus/blur hooks.
std::shared_ptr<nv::apple::NativeViewComponent> make_text_input_view_component();

}  // namespace nv::text_input::apple
#endif
