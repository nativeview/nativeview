#pragma once

#import "NveAppleSupport.h"

#include <cstdint>

namespace nve::apple {

/// Portable resolved virtual-keyboard classification shared across macOS CTest and iOS UIKit.
enum class ResolvedKeyboardKind : uint8_t {
  Default = 0,
  Email,
  Phone,
  Url,
  NumberPad,
  DecimalPad,
  WebSearch,
};

/// Portable return-key classification (`multiline` -> Default, `search` -> Search, else Done).
enum class ResolvedReturnKey : uint8_t {
  Default = 0,
  Search,
  Done,
};

/// Portable autocapitalization policy.
enum class ResolvedAutocap : uint8_t {
  None = 0,
  Words,
  Sentences,
};

/// Portable autocorrection policy (never forced to `No` when an autofill hint is active so iOS
/// QuickType autofill suggestions stay visible).
enum class ResolvedAutocorrect : uint8_t {
  Default = 0,
  No,
};

/// Cross-platform summary of resolved `AutofillHint`, `InputMode`, `InputKind`, `secure`, and
/// `multiline` behavior — directly unit-testable on macOS without a UIKit runtime.
struct ResolvedTextInputHints {
  uint8_t effective_input_mode{NVE_INPUT_MODE_TEXT};
  std::optional<uint8_t> autofill_hint{std::nullopt};
  ResolvedKeyboardKind keyboard{ResolvedKeyboardKind::Default};
  ResolvedReturnKey return_key{ResolvedReturnKey::Done};
  ResolvedAutocap autocap{ResolvedAutocap::Sentences};
  ResolvedAutocorrect autocorrect{ResolvedAutocorrect::Default};
  bool suppress_inline_prediction{false};
};

/// Resolves canonical `InputMode` / `InputKind` / `AutofillHint` / `secure` / `multiline` rules.
ResolvedTextInputHints resolve_text_input_hints(const NodeSemantics &sem) noexcept;

/// Applies native autofill (`UITextContentType` / `NSTextContentType`), keyboard type, return key,
/// autocapitalization, and autocorrection traits to a native Apple text input view.
void apply_text_input_hints(NvePlatformView *_Nullable view, const NodeSemantics &sem);

/// Returns `YES` when replacing `range` with `replacement` in `current` obeys `max_length`
/// (grapheme clusters via `NSStringEnumerationByComposedCharacterSequences`). Always returns `YES`
/// while IME marked text is active or when `max_length == 0` or the replacement shrinks text.
BOOL should_allow_text_input_replacement(
    NSString *_Nullable current,
    NSRange range,
    NSString *_Nullable replacement,
    uint32_t max_length,
    BOOL has_marked_text);

#if TARGET_OS_OSX
/// Maps a generated `NVE_AUTOFILL_HINT_*` integer enum to an AppKit `NSTextContentType` (or `nil`).
NSTextContentType _Nullable mac_content_type_for_autofill(std::optional<uint8_t> autofill_hint);
#else
/// Maps a generated `NVE_AUTOFILL_HINT_*` integer enum to a UIKit `UITextContentType` (or `nil`).
UITextContentType _Nullable ui_content_type_for_autofill(std::optional<uint8_t> autofill_hint);
/// Maps `ResolvedKeyboardKind` to `UIKeyboardType`.
UIKeyboardType ui_keyboard_type(ResolvedKeyboardKind kind) noexcept;
/// Maps `ResolvedReturnKey` to `UIReturnKeyType`.
UIReturnKeyType ui_return_key_type(ResolvedReturnKey kind) noexcept;
/// Maps `ResolvedAutocap` to `UITextAutocapitalizationType`.
UITextAutocapitalizationType ui_autocap_type(ResolvedAutocap kind) noexcept;
/// Maps `ResolvedAutocorrect` to `UITextAutocorrectionType`.
UITextAutocorrectionType ui_autocorrect_type(ResolvedAutocorrect kind) noexcept;
#endif

}  // namespace nve::apple
