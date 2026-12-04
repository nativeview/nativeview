#pragma once

#import "NveAppleTablePlugin.h"
#import "NveAppleTextInputHints.h"

#include <cstdint>
#include <memory>
#include <optional>
#include <string_view>

#ifdef __cplusplus
namespace nve::text_input::apple {

/// Decoded `nve.text_input` + interaction/disabled properties applied to a native Apple input view.
struct TextInputProps {
  std::string_view value;
  std::string_view placeholder;
  bool secure_text_entry{false};
  bool multiline{false};
  bool read_only{false};
  bool disabled{false};
  uint8_t input_kind{NVE_INPUT_KIND_TEXT};
  uint8_t input_mode{NVE_INPUT_MODE_TEXT};
  std::optional<uint8_t> autofill{std::nullopt};
  uint32_t max_length{0u};
};

/// `YES` while a native text input (`NSTextField`/`UITextField`/`UITextView`) has active IME composition.
BOOL is_text_input_composing_ime(NvePlatformView *_Nullable view);

/// Writes `text` into a native text input while preserving and clamping its caret/selection.
void write_text_input_preserving_selection(NvePlatformView *_Nullable view, NSString *_Nonnull text);

/// Applies placeholder, secure entry, multiline, read-only, enabled, autofill/keyboard hints, and
/// optional IME-safe text write onto a native Apple text input view.
void apply_text_input_props(NvePlatformView *_Nullable view, const TextInputProps &props, bool apply_text = true);

/// Returns an opt-in `NativeViewComponent` realizing `nve.text_input` (`NVE_TABLE_TEXT_INPUT_DESC`)
/// with `NveInputTextField` / `NveSecureInputTextField` on macOS and `NveIosTextField` /
/// `NveIosTextView` on UIKit, controlled-text echo suppression (`nve::text_input::ControlledText`),
/// IME composition lifecycle, autofill/inputMode hints, and focus/blur hooks.
std::shared_ptr<nve::apple::NativeViewComponent> make_text_input_view_component();

}  // namespace nve::text_input::apple
#endif
