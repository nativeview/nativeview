#pragma once

#import "NveAppleSupport.h"
#include <cstdint>

namespace nve::apple {

enum class ResolvedKeyboardKind : uint8_t { Default = 0, Email, Phone, Url, NumberPad, DecimalPad, WebSearch };
enum class ResolvedReturnKey : uint8_t { Default = 0, Search, Done };
enum class ResolvedAutocap : uint8_t { None = 0, Words, Sentences };
enum class ResolvedAutocorrect : uint8_t { Default = 0, No };

struct ResolvedTextInputHints {
  uint8_t effective_input_mode{NVE_INPUT_MODE_TEXT};
  std::optional<uint8_t> autofill_hint{std::nullopt};
  ResolvedKeyboardKind keyboard{ResolvedKeyboardKind::Default};
  ResolvedReturnKey return_key{ResolvedReturnKey::Done};
  ResolvedAutocap autocap{ResolvedAutocap::Sentences};
  ResolvedAutocorrect autocorrect{ResolvedAutocorrect::Default};
  bool suppress_inline_prediction{false};
};

ResolvedTextInputHints resolve_text_input_hints(const NodeSemantics &sem) noexcept;
void apply_text_input_hints(NvePlatformView *_Nullable view, const NodeSemantics &sem);
BOOL should_allow_text_input_replacement(NSString *_Nullable current, NSRange range, NSString *_Nullable replacement, uint32_t max_length, BOOL has_marked_text);

#if TARGET_OS_OSX
NSTextContentType _Nullable mac_content_type_for_autofill(std::optional<uint8_t> autofill_hint);
#else
UITextContentType _Nullable ui_content_type_for_autofill(std::optional<uint8_t> autofill_hint);
UIKeyboardType ui_keyboard_type(ResolvedKeyboardKind kind) noexcept;
UIReturnKeyType ui_return_key_type(ResolvedReturnKey kind) noexcept;
UITextAutocapitalizationType ui_autocap_type(ResolvedAutocap kind) noexcept;
UITextAutocorrectionType ui_autocorrect_type(ResolvedAutocorrect kind) noexcept;
#endif

}  // namespace nve::apple
