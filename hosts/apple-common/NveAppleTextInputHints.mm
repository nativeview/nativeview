#import "NveAppleTextInputHints.h"

namespace nve::apple {

namespace {

uint8_t effective_mode_for(uint8_t input_mode, uint8_t input_kind) noexcept {
  if (input_mode != NVE_INPUT_MODE_TEXT) {
    return input_mode;
  }
  switch (input_kind) {
    case NVE_INPUT_KIND_EMAIL: return NVE_INPUT_MODE_EMAIL;
    case NVE_INPUT_KIND_TEL: return NVE_INPUT_MODE_TEL;
    case NVE_INPUT_KIND_URL: return NVE_INPUT_MODE_URL;
    case NVE_INPUT_KIND_NUMBER: return NVE_INPUT_MODE_DECIMAL;
    case NVE_INPUT_KIND_SEARCH: return NVE_INPUT_MODE_SEARCH;
    default: return NVE_INPUT_MODE_TEXT;
  }
}

uint32_t grapheme_count(NSString *s) {
  if (s.length == 0u) return 0u;
  __block uint32_t count = 0u;
  [s enumerateSubstringsInRange:NSMakeRange(0u, s.length)
                        options:NSStringEnumerationByComposedCharacterSequences |
                                NSStringEnumerationSubstringNotRequired
                     usingBlock:^(__unused NSString *sub, __unused NSRange r, __unused NSRange enc,
                                  __unused BOOL *stop) {
                       ++count;
                     }];
  return count;
}

}  // namespace

ResolvedTextInputHints resolve_text_input_hints(const NodeSemantics &sem) noexcept {
  ResolvedTextInputHints out{};
  const uint8_t mode = effective_mode_for(sem.input_mode, sem.input_kind);
  const bool secure = sem.secure_text_entry || sem.input_kind == NVE_INPUT_KIND_PASSWORD;
  out.effective_input_mode = mode;
  out.autofill_hint = sem.autofill;

  if (secure) {
    // Numeric/PIN secure inputs keep the numeric keypad while remaining masked.
    if (mode == NVE_INPUT_MODE_NUMERIC || mode == NVE_INPUT_MODE_DECIMAL || mode == NVE_INPUT_MODE_TEL) {
      out.keyboard = ResolvedKeyboardKind::NumberPad;
    } else {
      out.keyboard = ResolvedKeyboardKind::Default;
    }
  } else {
    switch (mode) {
      case NVE_INPUT_MODE_EMAIL: out.keyboard = ResolvedKeyboardKind::Email; break;
      case NVE_INPUT_MODE_TEL: out.keyboard = ResolvedKeyboardKind::Phone; break;
      case NVE_INPUT_MODE_URL: out.keyboard = ResolvedKeyboardKind::Url; break;
      case NVE_INPUT_MODE_NUMERIC: out.keyboard = ResolvedKeyboardKind::NumberPad; break;
      case NVE_INPUT_MODE_DECIMAL: out.keyboard = ResolvedKeyboardKind::DecimalPad; break;
      case NVE_INPUT_MODE_SEARCH: out.keyboard = ResolvedKeyboardKind::WebSearch; break;
      default: out.keyboard = ResolvedKeyboardKind::Default; break;
    }
  }

  if (sem.multiline) {
    out.return_key = ResolvedReturnKey::Default;
  } else if (mode == NVE_INPUT_MODE_SEARCH || sem.input_kind == NVE_INPUT_KIND_SEARCH) {
    out.return_key = ResolvedReturnKey::Search;
  } else {
    out.return_key = ResolvedReturnKey::Done;
  }

  const bool explicit_off = sem.autofill.has_value() && *sem.autofill == NVE_AUTOFILL_HINT_OFF;
  const bool has_active_hint = sem.autofill.has_value() && *sem.autofill != NVE_AUTOFILL_HINT_OFF;
  out.suppress_inline_prediction = explicit_off;

  if (has_active_hint) {
    switch (*sem.autofill) {
      case NVE_AUTOFILL_HINT_NAME:
      case NVE_AUTOFILL_HINT_GIVEN_NAME:
      case NVE_AUTOFILL_HINT_FAMILY_NAME:
      case NVE_AUTOFILL_HINT_STREET_ADDRESS:
      case NVE_AUTOFILL_HINT_COUNTRY:
        out.autocap = secure ? ResolvedAutocap::None : ResolvedAutocap::Words;
        break;
      case NVE_AUTOFILL_HINT_EMAIL:
      case NVE_AUTOFILL_HINT_USERNAME:
      case NVE_AUTOFILL_HINT_CURRENT_PASSWORD:
      case NVE_AUTOFILL_HINT_NEW_PASSWORD:
      case NVE_AUTOFILL_HINT_ONE_TIME_CODE:
      case NVE_AUTOFILL_HINT_TEL:
      case NVE_AUTOFILL_HINT_POSTAL_CODE:
      case NVE_AUTOFILL_HINT_CC_NUMBER:
      case NVE_AUTOFILL_HINT_CC_EXP:
      case NVE_AUTOFILL_HINT_CC_CSC:
        out.autocap = ResolvedAutocap::None;
        break;
      default:
        out.autocap = secure ? ResolvedAutocap::None : ResolvedAutocap::Sentences;
        break;
    }
  } else if (secure || mode == NVE_INPUT_MODE_EMAIL || mode == NVE_INPUT_MODE_URL ||
             mode == NVE_INPUT_MODE_TEL || mode == NVE_INPUT_MODE_NUMERIC ||
             mode == NVE_INPUT_MODE_DECIMAL) {
    out.autocap = ResolvedAutocap::None;
  } else {
    out.autocap = ResolvedAutocap::Sentences;
  }

  // Never disable autocorrection when an active autofill hint is set: iOS hides the QuickType bar
  // (SMS OTP, email, credit card, address, name, password suggestions) when autocorrection is No.
  // Explicit `AutofillHint::Off` opts out of autocorrection/spellcheck/inline prediction, while an
  // absent autofill hint preserves default prose autocorrection for plain text inputs.
  if (has_active_hint) {
    out.autocorrect = ResolvedAutocorrect::Default;
  } else if (explicit_off || secure || mode == NVE_INPUT_MODE_EMAIL || mode == NVE_INPUT_MODE_URL ||
             mode == NVE_INPUT_MODE_TEL || mode == NVE_INPUT_MODE_NUMERIC ||
             mode == NVE_INPUT_MODE_DECIMAL) {
    out.autocorrect = ResolvedAutocorrect::No;
  } else {
    out.autocorrect = ResolvedAutocorrect::Default;
  }

  return out;
}

BOOL should_allow_text_input_replacement(
    NSString *current,
    NSRange range,
    NSString *replacement,
    uint32_t max_length,
    BOOL has_marked_text) {
  if (max_length == 0u || has_marked_text) return YES;
  NSString *rep = replacement ?: @"";
  if (rep.length == 0u) return YES;  // Always permit backspace / deletion.
  NSString *base = current ?: @"";
  if (range.location > base.length || range.length > base.length - range.location) {
    return YES;
  }
  // Permit multi-grapheme pastes / autofills so `handleTextInputEditOnNodeId` truncates them
  // cleanly to `max_length` graphemes instead of rejecting the entire paste.
  if (grapheme_count(rep) > 1u) return YES;
  NSString *proposed = [base stringByReplacingCharactersInRange:range withString:rep];
  if (proposed.length <= max_length) return YES;
  const uint32_t next_count = grapheme_count(proposed);
  if (next_count <= max_length) return YES;
  // Allow shrinking edits even when existing app-supplied text exceeded max_length.
  return next_count < grapheme_count(base);
}

#if TARGET_OS_OSX

NSTextContentType mac_content_type_for_autofill(std::optional<uint8_t> autofill_hint) {
  if (!autofill_hint.has_value()) return nil;
  switch (*autofill_hint) {
    case NVE_AUTOFILL_HINT_OFF: return nil;
    case NVE_AUTOFILL_HINT_USERNAME: return NSTextContentTypeUsername;
    case NVE_AUTOFILL_HINT_CURRENT_PASSWORD: return NSTextContentTypePassword;
    case NVE_AUTOFILL_HINT_ONE_TIME_CODE: return NSTextContentTypeOneTimeCode;
    default: break;
  }
  if (@available(macOS 14.0, *)) {
    switch (*autofill_hint) {
      case NVE_AUTOFILL_HINT_NAME: return NSTextContentTypeName;
      case NVE_AUTOFILL_HINT_GIVEN_NAME: return NSTextContentTypeGivenName;
      case NVE_AUTOFILL_HINT_FAMILY_NAME: return NSTextContentTypeFamilyName;
      case NVE_AUTOFILL_HINT_EMAIL: return NSTextContentTypeEmailAddress;
      case NVE_AUTOFILL_HINT_NEW_PASSWORD: return NSTextContentTypeNewPassword;
      case NVE_AUTOFILL_HINT_TEL: return NSTextContentTypeTelephoneNumber;
      case NVE_AUTOFILL_HINT_STREET_ADDRESS: return NSTextContentTypeFullStreetAddress;
      case NVE_AUTOFILL_HINT_POSTAL_CODE: return NSTextContentTypePostalCode;
      case NVE_AUTOFILL_HINT_COUNTRY: return NSTextContentTypeCountryName;
      case NVE_AUTOFILL_HINT_CC_NUMBER: return NSTextContentTypeCreditCardNumber;
      case NVE_AUTOFILL_HINT_CC_EXP: return NSTextContentTypeCreditCardExpiration;
      case NVE_AUTOFILL_HINT_CC_CSC: return NSTextContentTypeCreditCardSecurityCode;
      default: return nil;
    }
  }
  return nil;
}

void apply_text_input_hints(NvePlatformView *view, const NodeSemantics &sem) {
  if (![view isKindOfClass:[NSTextField class]]) return;
  NSTextField *field = (NSTextField *)view;
  field.contentType = mac_content_type_for_autofill(sem.autofill);
}

#else

UITextContentType ui_content_type_for_autofill(std::optional<uint8_t> autofill_hint) {
  if (!autofill_hint.has_value()) return nil;
  switch (*autofill_hint) {
    case NVE_AUTOFILL_HINT_OFF: return nil;
    case NVE_AUTOFILL_HINT_NAME: return UITextContentTypeName;
    case NVE_AUTOFILL_HINT_GIVEN_NAME: return UITextContentTypeGivenName;
    case NVE_AUTOFILL_HINT_FAMILY_NAME: return UITextContentTypeFamilyName;
    case NVE_AUTOFILL_HINT_EMAIL: return UITextContentTypeEmailAddress;
    case NVE_AUTOFILL_HINT_USERNAME: return UITextContentTypeUsername;
    case NVE_AUTOFILL_HINT_CURRENT_PASSWORD: return UITextContentTypePassword;
    case NVE_AUTOFILL_HINT_NEW_PASSWORD: return UITextContentTypeNewPassword;
    case NVE_AUTOFILL_HINT_ONE_TIME_CODE: return UITextContentTypeOneTimeCode;
    case NVE_AUTOFILL_HINT_TEL: return UITextContentTypeTelephoneNumber;
    case NVE_AUTOFILL_HINT_STREET_ADDRESS: return UITextContentTypeFullStreetAddress;
    case NVE_AUTOFILL_HINT_POSTAL_CODE: return UITextContentTypePostalCode;
    case NVE_AUTOFILL_HINT_COUNTRY: return UITextContentTypeCountryName;
    case NVE_AUTOFILL_HINT_CC_NUMBER: return UITextContentTypeCreditCardNumber;
    case NVE_AUTOFILL_HINT_CC_EXP:
      if (@available(iOS 17.0, tvOS 17.0, visionOS 1.0, *)) {
        return UITextContentTypeCreditCardExpiration;
      }
      return nil;
    case NVE_AUTOFILL_HINT_CC_CSC:
      if (@available(iOS 17.0, tvOS 17.0, visionOS 1.0, *)) {
        return UITextContentTypeCreditCardSecurityCode;
      }
      return nil;
    default: return nil;
  }
}

UIKeyboardType ui_keyboard_type(ResolvedKeyboardKind kind) noexcept {
  switch (kind) {
    case ResolvedKeyboardKind::Email: return UIKeyboardTypeEmailAddress;
    case ResolvedKeyboardKind::Phone: return UIKeyboardTypePhonePad;
    case ResolvedKeyboardKind::Url: return UIKeyboardTypeURL;
    case ResolvedKeyboardKind::NumberPad: return UIKeyboardTypeNumberPad;
    case ResolvedKeyboardKind::DecimalPad: return UIKeyboardTypeDecimalPad;
    case ResolvedKeyboardKind::WebSearch: return UIKeyboardTypeWebSearch;
    case ResolvedKeyboardKind::Default: return UIKeyboardTypeDefault;
  }
  return UIKeyboardTypeDefault;
}

UIReturnKeyType ui_return_key_type(ResolvedReturnKey kind) noexcept {
  switch (kind) {
    case ResolvedReturnKey::Default: return UIReturnKeyDefault;
    case ResolvedReturnKey::Search: return UIReturnKeySearch;
    case ResolvedReturnKey::Done: return UIReturnKeyDone;
  }
  return UIReturnKeyDone;
}

UITextAutocapitalizationType ui_autocap_type(ResolvedAutocap kind) noexcept {
  switch (kind) {
    case ResolvedAutocap::None: return UITextAutocapitalizationTypeNone;
    case ResolvedAutocap::Words: return UITextAutocapitalizationTypeWords;
    case ResolvedAutocap::Sentences: return UITextAutocapitalizationTypeSentences;
  }
  return UITextAutocapitalizationTypeSentences;
}

UITextAutocorrectionType ui_autocorrect_type(ResolvedAutocorrect kind) noexcept {
  switch (kind) {
    case ResolvedAutocorrect::No: return UITextAutocorrectionTypeNo;
    case ResolvedAutocorrect::Default: return UITextAutocorrectionTypeDefault;
  }
  return UITextAutocorrectionTypeDefault;
}

void apply_text_input_hints(NvePlatformView *view, const NodeSemantics &sem) {
  if (view == nil) return;
  const ResolvedTextInputHints hints = resolve_text_input_hints(sem);
  UITextContentType contentType = ui_content_type_for_autofill(hints.autofill_hint);
  const UIKeyboardType kb = ui_keyboard_type(hints.keyboard);
  const UIReturnKeyType ret = ui_return_key_type(hints.return_key);
  const UITextAutocapitalizationType autocap = ui_autocap_type(hints.autocap);
  const UITextAutocorrectionType autocorrect = ui_autocorrect_type(hints.autocorrect);
  const UITextSpellCheckingType spell =
      hints.autocorrect == ResolvedAutocorrect::No ? UITextSpellCheckingTypeNo : UITextSpellCheckingTypeDefault;

  if ([view isKindOfClass:[UITextField class]]) {
    UITextField *field = (UITextField *)view;
    if (field.textContentType != contentType) field.textContentType = contentType;
    if (field.keyboardType != kb) field.keyboardType = kb;
    if (field.returnKeyType != ret) field.returnKeyType = ret;
    if (field.autocapitalizationType != autocap) field.autocapitalizationType = autocap;
    if (field.autocorrectionType != autocorrect) field.autocorrectionType = autocorrect;
    if (field.spellCheckingType != spell) field.spellCheckingType = spell;
    if (@available(iOS 17.0, tvOS 17.0, visionOS 1.0, *)) {
      const UITextInlinePredictionType pred =
          hints.suppress_inline_prediction ? UITextInlinePredictionTypeNo : UITextInlinePredictionTypeDefault;
      if (field.inlinePredictionType != pred) field.inlinePredictionType = pred;
    }
  } else if ([view isKindOfClass:[UITextView class]]) {
    UITextView *tv = (UITextView *)view;
    if (tv.textContentType != contentType) tv.textContentType = contentType;
    if (tv.keyboardType != kb) tv.keyboardType = kb;
    if (tv.returnKeyType != ret) tv.returnKeyType = ret;
    if (tv.autocapitalizationType != autocap) tv.autocapitalizationType = autocap;
    if (tv.autocorrectionType != autocorrect) tv.autocorrectionType = autocorrect;
    if (tv.spellCheckingType != spell) tv.spellCheckingType = spell;
    if (@available(iOS 17.0, tvOS 17.0, visionOS 1.0, *)) {
      const UITextInlinePredictionType pred =
          hints.suppress_inline_prediction ? UITextInlinePredictionTypeNo : UITextInlinePredictionTypeDefault;
      if (tv.inlinePredictionType != pred) tv.inlinePredictionType = pred;
    }
  }
}

#endif

}  // namespace nve::apple
