#import <nv/text_input/apple/hints.h>

#include <nv/text_input/hints.hpp>

namespace nv::text_input::apple {

namespace {

uint32_t count_graphemes(NSString *s) {
  if (s.length == 0u) return 0u;
  __block uint32_t n = 0u;
  [s enumerateSubstringsInRange:NSMakeRange(0u, s.length)
                        options:NSStringEnumerationByComposedCharacterSequences | NSStringEnumerationSubstringNotRequired
                     usingBlock:^(__unused NSString *a, __unused NSRange b, __unused NSRange c, __unused BOOL *d) {
                       ++n;
                     }];
  return n;
}

}  // namespace

ResolvedTextInputHints resolve_text_input_hints(const TextInputHintsInput &in) noexcept {
  ResolvedTextInputHints o{};
  const uint8_t mode = static_cast<uint8_t>(nv::text_input::effective_input_mode(in.input_mode, in.input_kind));
  const bool sec = nv::text_input::is_secure_input(in.secure_text_entry, in.input_kind);
  o.effective_input_mode = mode;
  o.autofill_hint = in.autofill_hint;

  if (sec) {
    o.keyboard = (mode == NV_INPUT_MODE_NUMERIC || mode == NV_INPUT_MODE_DECIMAL || mode == NV_INPUT_MODE_TEL)
                     ? ResolvedKeyboardKind::NumberPad
                     : ResolvedKeyboardKind::Default;
  } else {
    switch (mode) {
      case NV_INPUT_MODE_EMAIL: o.keyboard = ResolvedKeyboardKind::Email; break;
      case NV_INPUT_MODE_TEL: o.keyboard = ResolvedKeyboardKind::Phone; break;
      case NV_INPUT_MODE_URL: o.keyboard = ResolvedKeyboardKind::Url; break;
      case NV_INPUT_MODE_NUMERIC: o.keyboard = ResolvedKeyboardKind::NumberPad; break;
      case NV_INPUT_MODE_DECIMAL: o.keyboard = ResolvedKeyboardKind::DecimalPad; break;
      case NV_INPUT_MODE_SEARCH: o.keyboard = ResolvedKeyboardKind::WebSearch; break;
      default: o.keyboard = ResolvedKeyboardKind::Default; break;
    }
  }

  o.return_key = in.multiline
                     ? ResolvedReturnKey::Default
                     : ((mode == NV_INPUT_MODE_SEARCH || in.input_kind == NV_INPUT_KIND_SEARCH)
                            ? ResolvedReturnKey::Search
                            : ResolvedReturnKey::Done);

  const bool exp_off = in.autofill_hint.has_value() && *in.autofill_hint == NV_AUTOFILL_HINT_OFF;
  const bool active = in.autofill_hint.has_value() && *in.autofill_hint != NV_AUTOFILL_HINT_OFF;
  const bool non_prose = (mode == NV_INPUT_MODE_EMAIL || mode == NV_INPUT_MODE_URL || mode == NV_INPUT_MODE_TEL ||
                          mode == NV_INPUT_MODE_NUMERIC || mode == NV_INPUT_MODE_DECIMAL);
  o.suppress_inline_prediction = exp_off;

  if (active) {
    switch (*in.autofill_hint) {
      case NV_AUTOFILL_HINT_NAME:
      case NV_AUTOFILL_HINT_GIVEN_NAME:
      case NV_AUTOFILL_HINT_FAMILY_NAME:
      case NV_AUTOFILL_HINT_STREET_ADDRESS:
      case NV_AUTOFILL_HINT_COUNTRY:
        o.autocap = sec ? ResolvedAutocap::None : ResolvedAutocap::Words;
        break;
      case NV_AUTOFILL_HINT_EMAIL:
      case NV_AUTOFILL_HINT_USERNAME:
      case NV_AUTOFILL_HINT_CURRENT_PASSWORD:
      case NV_AUTOFILL_HINT_NEW_PASSWORD:
      case NV_AUTOFILL_HINT_ONE_TIME_CODE:
      case NV_AUTOFILL_HINT_TEL:
      case NV_AUTOFILL_HINT_POSTAL_CODE:
      case NV_AUTOFILL_HINT_CC_NUMBER:
      case NV_AUTOFILL_HINT_CC_EXP:
      case NV_AUTOFILL_HINT_CC_CSC:
        o.autocap = ResolvedAutocap::None;
        break;
      default:
        o.autocap = sec ? ResolvedAutocap::None : ResolvedAutocap::Sentences;
        break;
    }
  } else {
    o.autocap = (sec || non_prose) ? ResolvedAutocap::None : ResolvedAutocap::Sentences;
  }

  // Autofill needs autocorrection: without it, iOS does not suggest what it knows from the contacts.
  o.autocorrect = active
                      ? ResolvedAutocorrect::Default
                      : ((exp_off || sec || non_prose) ? ResolvedAutocorrect::No : ResolvedAutocorrect::Default);
  // An address, a name to sign in with or a code has no spelling, also where autofill suggests one.
  o.checks_spelling = o.autocorrect == ResolvedAutocorrect::Default && !non_prose && o.autocap != ResolvedAutocap::None;
  return o;
}

BOOL should_allow_text_input_replacement(
    NSString *cur, NSRange r, NSString *rep, uint32_t max_len, BOOL marked) {
  if (max_len == 0u || marked || rep.length == 0u) return YES;
  NSString *base = cur ?: @"";
  if (r.location == NSNotFound || r.location > base.length || r.length > base.length - r.location ||
      count_graphemes(rep) > 1u) {
    return YES;
  }
  NSString *next = [base stringByReplacingCharactersInRange:r withString:rep];
  if (next.length <= max_len) return YES;
  const uint32_t nc = count_graphemes(next);
  return nc <= max_len || nc < count_graphemes(base);
}

#if TARGET_OS_OSX

NSTextContentType mac_content_type_for_autofill(std::optional<uint8_t> hint) {
  if (!hint.has_value() || *hint == NV_AUTOFILL_HINT_OFF) return nil;
  const uint8_t h = *hint;
  if (h == NV_AUTOFILL_HINT_USERNAME) return NSTextContentTypeUsername;
  if (h == NV_AUTOFILL_HINT_CURRENT_PASSWORD) return NSTextContentTypePassword;
  if (h == NV_AUTOFILL_HINT_ONE_TIME_CODE) return NSTextContentTypeOneTimeCode;
  if (@available(macOS 14.0, *)) {
    switch (h) {
      case NV_AUTOFILL_HINT_NAME: return NSTextContentTypeName;
      case NV_AUTOFILL_HINT_GIVEN_NAME: return NSTextContentTypeGivenName;
      case NV_AUTOFILL_HINT_FAMILY_NAME: return NSTextContentTypeFamilyName;
      case NV_AUTOFILL_HINT_EMAIL: return NSTextContentTypeEmailAddress;
      case NV_AUTOFILL_HINT_NEW_PASSWORD: return NSTextContentTypeNewPassword;
      case NV_AUTOFILL_HINT_TEL: return NSTextContentTypeTelephoneNumber;
      case NV_AUTOFILL_HINT_STREET_ADDRESS: return NSTextContentTypeFullStreetAddress;
      case NV_AUTOFILL_HINT_POSTAL_CODE: return NSTextContentTypePostalCode;
      case NV_AUTOFILL_HINT_COUNTRY: return NSTextContentTypeCountryName;
      case NV_AUTOFILL_HINT_CC_NUMBER: return NSTextContentTypeCreditCardNumber;
      case NV_AUTOFILL_HINT_CC_EXP: return NSTextContentTypeCreditCardExpiration;
      case NV_AUTOFILL_HINT_CC_CSC: return NSTextContentTypeCreditCardSecurityCode;
      default: return nil;
    }
  }
  return nil;
}

void apply_text_input_hints(NvPlatformView *view, const TextInputHintsInput &input) {
  if ([view isKindOfClass:[NSTextField class]]) {
    ((NSTextField *)view).contentType = mac_content_type_for_autofill(input.autofill_hint);
  }
}

#else

UITextContentType ui_content_type_for_autofill(std::optional<uint8_t> hint) {
  if (!hint.has_value() || *hint == NV_AUTOFILL_HINT_OFF) return nil;
  switch (*hint) {
    case NV_AUTOFILL_HINT_NAME: return UITextContentTypeName;
    case NV_AUTOFILL_HINT_GIVEN_NAME: return UITextContentTypeGivenName;
    case NV_AUTOFILL_HINT_FAMILY_NAME: return UITextContentTypeFamilyName;
    case NV_AUTOFILL_HINT_EMAIL: return UITextContentTypeEmailAddress;
    case NV_AUTOFILL_HINT_USERNAME: return UITextContentTypeUsername;
    case NV_AUTOFILL_HINT_CURRENT_PASSWORD: return UITextContentTypePassword;
    case NV_AUTOFILL_HINT_NEW_PASSWORD: return UITextContentTypeNewPassword;
    case NV_AUTOFILL_HINT_ONE_TIME_CODE: return UITextContentTypeOneTimeCode;
    case NV_AUTOFILL_HINT_TEL: return UITextContentTypeTelephoneNumber;
    case NV_AUTOFILL_HINT_STREET_ADDRESS: return UITextContentTypeFullStreetAddress;
    case NV_AUTOFILL_HINT_POSTAL_CODE: return UITextContentTypePostalCode;
    case NV_AUTOFILL_HINT_COUNTRY: return UITextContentTypeCountryName;
    case NV_AUTOFILL_HINT_CC_NUMBER: return UITextContentTypeCreditCardNumber;
    case NV_AUTOFILL_HINT_CC_EXP:
      if (@available(iOS 17.0, tvOS 17.0, visionOS 1.0, *)) return UITextContentTypeCreditCardExpiration;
      return nil;
    case NV_AUTOFILL_HINT_CC_CSC:
      if (@available(iOS 17.0, tvOS 17.0, visionOS 1.0, *)) return UITextContentTypeCreditCardSecurityCode;
      return nil;
    default: return nil;
  }
}

#if !TARGET_OS_TV
UIKeyboardType ui_keyboard_type(ResolvedKeyboardKind k) noexcept {
  static constexpr UIKeyboardType kMap[] = {
      UIKeyboardTypeDefault, UIKeyboardTypeEmailAddress, UIKeyboardTypePhonePad, UIKeyboardTypeURL,
      UIKeyboardTypeNumberPad, UIKeyboardTypeDecimalPad, UIKeyboardTypeWebSearch,
  };
  const auto idx = static_cast<unsigned>(k);
  return idx < 7u ? kMap[idx] : UIKeyboardTypeDefault;
}

UIReturnKeyType ui_return_key_type(ResolvedReturnKey k) noexcept {
  switch (k) {
    case ResolvedReturnKey::Default: return UIReturnKeyDefault;
    case ResolvedReturnKey::Search: return UIReturnKeySearch;
    case ResolvedReturnKey::Done: return UIReturnKeyDone;
  }
  return UIReturnKeyDone;
}

UITextAutocapitalizationType ui_autocap_type(ResolvedAutocap k) noexcept {
  switch (k) {
    case ResolvedAutocap::None: return UITextAutocapitalizationTypeNone;
    case ResolvedAutocap::Words: return UITextAutocapitalizationTypeWords;
    case ResolvedAutocap::Sentences: return UITextAutocapitalizationTypeSentences;
  }
  return UITextAutocapitalizationTypeSentences;
}

UITextAutocorrectionType ui_autocorrect_type(ResolvedAutocorrect k) noexcept {
  return k == ResolvedAutocorrect::No ? UITextAutocorrectionTypeNo : UITextAutocorrectionTypeDefault;
}

static void apply_uikit_traits(id<UITextInputTraits> t, const ResolvedTextInputHints &h) {
  UITextContentType ct = ui_content_type_for_autofill(h.autofill_hint);
  const UIKeyboardType kb = ui_keyboard_type(h.keyboard);
  const UIReturnKeyType ret = ui_return_key_type(h.return_key);
  const UITextAutocapitalizationType ac = ui_autocap_type(h.autocap);
  const UITextAutocorrectionType ar = ui_autocorrect_type(h.autocorrect);
  const UITextSpellCheckingType sp = h.checks_spelling ? UITextSpellCheckingTypeDefault : UITextSpellCheckingTypeNo;
  if (t.textContentType != ct) t.textContentType = ct;
  if (t.keyboardType != kb) t.keyboardType = kb;
  if (t.returnKeyType != ret) t.returnKeyType = ret;
  if (t.autocapitalizationType != ac) t.autocapitalizationType = ac;
  if (t.autocorrectionType != ar) t.autocorrectionType = ar;
  if (t.spellCheckingType != sp) t.spellCheckingType = sp;
  if (@available(iOS 17.0, tvOS 17.0, visionOS 1.0, *)) {
    const UITextInlinePredictionType pr =
        h.suppress_inline_prediction ? UITextInlinePredictionTypeNo : UITextInlinePredictionTypeDefault;
    if (t.inlinePredictionType != pr) t.inlinePredictionType = pr;
  }
}

void apply_text_input_hints(NvPlatformView *view, const TextInputHintsInput &input) {
  if (view == nil) return;
  const ResolvedTextInputHints h = resolve_text_input_hints(input);
  if ([view isKindOfClass:[UITextField class]]) {
    apply_uikit_traits((UITextField *)view, h);
  } else if ([view isKindOfClass:[UITextView class]]) {
    apply_uikit_traits((UITextView *)view, h);
  }
}
#else
void apply_text_input_hints(NvPlatformView *view, const TextInputHintsInput &input) {
  (void)view;
  (void)input;
}
#endif

#endif

}  // namespace nv::text_input::apple
