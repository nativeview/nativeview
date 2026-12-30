#pragma once

#import <nv/apple/table_plugin.h>
#import <nv/text_input/apple/hints.h>

#include <nv/text_input/offsets.hpp>
#include <nv/text_input/nv_text_input_tables.generated.h>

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
  uint32_t selection_start{0u};
  uint32_t selection_end{0u};
  uint32_t selection_gen{0u};
  std::optional<uint32_t> placeholder_color_rgba{std::nullopt};
};

/// Converts a canonical UTF-8 `TextSelection` into an ordered, clamped UTF-16 `NSRange` within `utf8`.
NSRange nsrange_from_utf8_selection(std::string_view utf8, nv::text_input::TextSelection sel) noexcept;

/// Converts a UTF-16 `NSRange` within `utf8` into a canonical UTF-8 `TextSelection`, clamping
/// mid-surrogate and out-of-bounds indices safely (`std::nullopt` when `location == NSNotFound`).
std::optional<nv::text_input::TextSelection> utf8_selection_from_nsrange(std::string_view utf8, NSRange range) noexcept;

/// Reads the live caret/selection from a native Apple text input as canonical UTF-8 byte offsets.
std::optional<nv::text_input::TextSelection> read_text_input_selection(NvPlatformView *_Nullable view,
                                                                       std::string_view utf8);

/// Applies a canonical UTF-8 `TextSelection` to a live native Apple text input (`false` when
/// composing IME or when an unfocused `NSTextField` has no active field editor).
bool write_text_input_selection(NvPlatformView *_Nullable view, std::string_view utf8,
                                nv::text_input::TextSelection sel);

/// `YES` while a native text input (`NSTextField`/`UITextField`/`UITextView`) has active IME composition.
BOOL is_text_input_composing_ime(NvPlatformView *_Nullable view);

/// Restores the live selection or its projection past a rejected edit, clamped to grapheme boundaries.
/// For a length clamp, excess is the UTF-16 range removed from the live editor.
void write_text_input_preserving_selection(NvPlatformView *_Nullable view, NSString *_Nonnull text,
                                           std::optional<NSRange> projected = std::nullopt, NSRange excess = {});

/// Applies placeholder, secure entry, multiline, read-only, enabled, autofill/keyboard hints, and
/// optional IME-safe text write onto a native Apple text input view.
void apply_text_input_props(NvPlatformView *_Nullable view, const TextInputProps &props, bool apply_text = true);

/// Returns an opt-in `NativeViewComponent` realizing `nv.text_input` (`NV_TABLE_TEXT_INPUT_DESC`)
/// with `NvInputTextField` / `NvSecureInputTextField` on macOS and `NvIosTextField` /
/// `NvIosTextView` on UIKit, controlled-text echo suppression (`nv::text_input::ControlledText`),
/// IME composition lifecycle, autofill/inputMode hints, and focus/blur hooks.
std::shared_ptr<nv::apple::NativeViewComponent> make_text_input_view_component();

}  // namespace nv::text_input::apple
NV_APPLE_DEFINE_LAZY_PLUGIN(nv::text_input::apple::make_text_input_view_component, NV_TABLE_TEXT_INPUT_KEY, nullptr)
#endif
