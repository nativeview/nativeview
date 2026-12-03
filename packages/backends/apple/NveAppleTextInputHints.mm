#import "NveAppleTextInputHints.h"
#import <nve_apple_text_hints_core.h>

namespace nve::apple {

namespace {
NveAppleTextInputHintsInput to_core(const NodeSemantics &s) noexcept {
  return NveAppleTextInputHintsInput{s.input_kind, s.input_mode, s.autofill.value_or(0u), s.autofill.has_value(), s.secure_text_entry, s.multiline};
}
}  // namespace

ResolvedTextInputHints resolve_text_input_hints(const NodeSemantics &sem) noexcept {
  const NveAppleResolvedTextInputHints r = nve_apple_resolve_text_input_hints(to_core(sem));
  return ResolvedTextInputHints{
      r.effective_input_mode,
      r.has_autofill ? std::optional<uint8_t>{r.autofill_hint} : std::nullopt,
      static_cast<ResolvedKeyboardKind>(static_cast<uint8_t>(r.keyboard)),
      static_cast<ResolvedReturnKey>(static_cast<uint8_t>(r.return_key)),
      static_cast<ResolvedAutocap>(static_cast<uint8_t>(r.autocap)),
      static_cast<ResolvedAutocorrect>(static_cast<uint8_t>(r.autocorrect)),
      r.suppress_inline_prediction,
  };
}

BOOL should_allow_text_input_replacement(NSString *cur, NSRange r, NSString *rep, uint32_t max_len, BOOL marked) {
  return nve_apple_should_allow_text_input_replacement(cur, r, rep, max_len, marked);
}

#if TARGET_OS_OSX
NSTextContentType mac_content_type_for_autofill(std::optional<uint8_t> h) {
  return nve_apple_mac_content_type_for_autofill(h.has_value(), h.value_or(0u));
}
void apply_text_input_hints(NvePlatformView *view, const NodeSemantics &sem) {
  if ([view isKindOfClass:[NSTextField class]]) nve_apple_apply_text_input_hints_mac((NSTextField *)view, to_core(sem));
}
#else
UITextContentType ui_content_type_for_autofill(std::optional<uint8_t> h) {
  return nve_apple_ui_content_type_for_autofill(h.has_value(), h.value_or(0u));
}
UIKeyboardType ui_keyboard_type(ResolvedKeyboardKind k) noexcept { return nve_apple_ui_keyboard_type(static_cast<NveAppleKeyboardKind>(static_cast<uint8_t>(k))); }
UIReturnKeyType ui_return_key_type(ResolvedReturnKey k) noexcept { return nve_apple_ui_return_key_type(static_cast<NveAppleReturnKey>(static_cast<uint8_t>(k))); }
UITextAutocapitalizationType ui_autocap_type(ResolvedAutocap k) noexcept { return nve_apple_ui_autocap_type(static_cast<NveAppleAutocap>(static_cast<uint8_t>(k))); }
UITextAutocorrectionType ui_autocorrect_type(ResolvedAutocorrect k) noexcept { return nve_apple_ui_autocorrect_type(static_cast<NveAppleAutocorrect>(static_cast<uint8_t>(k))); }
void apply_text_input_hints(NvePlatformView *view, const NodeSemantics &sem) { nve_apple_apply_text_input_hints_uikit(view, to_core(sem)); }
#endif

}  // namespace nve::apple
