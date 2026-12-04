#pragma once

#import "NveAppleSupport.h"

#include <nve/text_input/nve_text_input_tables.generated.h>

#include <cstdint>
#include <optional>

namespace nve::text_input::apple {

enum class ResolvedKeyboardKind : uint8_t { Default = 0, Email, Phone, Url, NumberPad, DecimalPad, WebSearch };
enum class ResolvedReturnKey : uint8_t { Default = 0, Search, Done };
enum class ResolvedAutocap : uint8_t { None = 0, Words, Sentences };
enum class ResolvedAutocorrect : uint8_t { Default = 0, No };

struct TextInputHintsInput {
  uint8_t input_kind{NVE_INPUT_KIND_TEXT};
  uint8_t input_mode{NVE_INPUT_MODE_TEXT};
  std::optional<uint8_t> autofill_hint{std::nullopt};
  bool secure_text_entry{false};
  bool multiline{false};
};

struct ResolvedTextInputHints {
  uint8_t effective_input_mode{NVE_INPUT_MODE_TEXT};
  std::optional<uint8_t> autofill_hint{std::nullopt};
  ResolvedKeyboardKind keyboard{ResolvedKeyboardKind::Default};
  ResolvedReturnKey return_key{ResolvedReturnKey::Done};
  ResolvedAutocap autocap{ResolvedAutocap::Sentences};
  ResolvedAutocorrect autocorrect{ResolvedAutocorrect::Default};
  bool suppress_inline_prediction{false};
};

[[nodiscard]] ResolvedTextInputHints resolve_text_input_hints(const TextInputHintsInput &input) noexcept;
void apply_text_input_hints(NvePlatformView *_Nullable view, const TextInputHintsInput &input);
[[nodiscard]] BOOL should_allow_text_input_replacement(
    NSString *_Nullable current, NSRange range, NSString *_Nullable replacement,
    uint32_t max_length, BOOL has_marked_text);

#if TARGET_OS_OSX
NSTextContentType _Nullable mac_content_type_for_autofill(std::optional<uint8_t> autofill_hint);
#else
UITextContentType _Nullable ui_content_type_for_autofill(std::optional<uint8_t> autofill_hint);
#if !TARGET_OS_TV
UIKeyboardType ui_keyboard_type(ResolvedKeyboardKind kind) noexcept;
UIReturnKeyType ui_return_key_type(ResolvedReturnKey kind) noexcept;
UITextAutocapitalizationType ui_autocap_type(ResolvedAutocap kind) noexcept;
UITextAutocorrectionType ui_autocorrect_type(ResolvedAutocorrect kind) noexcept;
#endif
#endif

}  // namespace nve::text_input::apple
