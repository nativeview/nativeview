#import "nve_apple_text_hints_core.h"

#if __has_include(<nve/generated/nve_tables.generated.h>)
#include <nve/generated/nve_tables.generated.h>
#else
#include "../../../../packages/core/host-cxx/include/nve/generated/nve_tables.generated.h"
#endif

#if !__has_feature(objc_arc)
#error "nve_apple_text_hints_core.m requires ARC (-fobjc-arc)"
#endif

static uint8_t nve_eff_mode(uint8_t mode, uint8_t kind) {
  if (mode != NVE_INPUT_MODE_TEXT) return mode;
  switch (kind) {
    case NVE_INPUT_KIND_EMAIL: return NVE_INPUT_MODE_EMAIL;
    case NVE_INPUT_KIND_TEL: return NVE_INPUT_MODE_TEL;
    case NVE_INPUT_KIND_URL: return NVE_INPUT_MODE_URL;
    case NVE_INPUT_KIND_NUMBER: return NVE_INPUT_MODE_DECIMAL;
    case NVE_INPUT_KIND_SEARCH: return NVE_INPUT_MODE_SEARCH;
    default: return NVE_INPUT_MODE_TEXT;
  }
}

static uint32_t nve_graphemes(NSString *s) {
  if (!s.length) return 0u;
  __block uint32_t n = 0u;
  [s enumerateSubstringsInRange:NSMakeRange(0u, s.length)
                        options:NSStringEnumerationByComposedCharacterSequences | NSStringEnumerationSubstringNotRequired
                     usingBlock:^(__unused NSString *a, __unused NSRange b, __unused NSRange c, __unused BOOL *d) { ++n; }];
  return n;
}

NveAppleResolvedTextInputHints nve_apple_resolve_text_input_hints(NveAppleTextInputHintsInput in) {
  NveAppleResolvedTextInputHints o = {0};
  const uint8_t mode = nve_eff_mode(in.input_mode, in.input_kind);
  const bool sec = in.secure_text_entry || in.input_kind == NVE_INPUT_KIND_PASSWORD;
  o.effective_input_mode = mode; o.autofill_hint = in.autofill_hint; o.has_autofill = in.has_autofill;
  if (sec) {
    o.keyboard = (mode == NVE_INPUT_MODE_NUMERIC || mode == NVE_INPUT_MODE_DECIMAL || mode == NVE_INPUT_MODE_TEL)
                     ? NVE_APPLE_KEYBOARD_NUMBER_PAD : NVE_APPLE_KEYBOARD_DEFAULT;
  } else {
    switch (mode) {
      case NVE_INPUT_MODE_EMAIL: o.keyboard = NVE_APPLE_KEYBOARD_EMAIL; break;
      case NVE_INPUT_MODE_TEL: o.keyboard = NVE_APPLE_KEYBOARD_PHONE; break;
      case NVE_INPUT_MODE_URL: o.keyboard = NVE_APPLE_KEYBOARD_URL; break;
      case NVE_INPUT_MODE_NUMERIC: o.keyboard = NVE_APPLE_KEYBOARD_NUMBER_PAD; break;
      case NVE_INPUT_MODE_DECIMAL: o.keyboard = NVE_APPLE_KEYBOARD_DECIMAL_PAD; break;
      case NVE_INPUT_MODE_SEARCH: o.keyboard = NVE_APPLE_KEYBOARD_WEB_SEARCH; break;
      default: o.keyboard = NVE_APPLE_KEYBOARD_DEFAULT; break;
    }
  }
  o.return_key = in.multiline ? NVE_APPLE_RETURN_KEY_DEFAULT
      : ((mode == NVE_INPUT_MODE_SEARCH || in.input_kind == NVE_INPUT_KIND_SEARCH) ? NVE_APPLE_RETURN_KEY_SEARCH : NVE_APPLE_RETURN_KEY_DONE);
  const bool expOff = in.has_autofill && in.autofill_hint == NVE_AUTOFILL_HINT_OFF;
  const bool active = in.has_autofill && in.autofill_hint != NVE_AUTOFILL_HINT_OFF;
  const bool nonProse = (mode == NVE_INPUT_MODE_EMAIL || mode == NVE_INPUT_MODE_URL || mode == NVE_INPUT_MODE_TEL ||
                         mode == NVE_INPUT_MODE_NUMERIC || mode == NVE_INPUT_MODE_DECIMAL);
  o.suppress_inline_prediction = expOff;
  if (active) {
    switch (in.autofill_hint) {
      case NVE_AUTOFILL_HINT_NAME: case NVE_AUTOFILL_HINT_GIVEN_NAME: case NVE_AUTOFILL_HINT_FAMILY_NAME:
      case NVE_AUTOFILL_HINT_STREET_ADDRESS: case NVE_AUTOFILL_HINT_COUNTRY:
        o.autocap = sec ? NVE_APPLE_AUTOCAP_NONE : NVE_APPLE_AUTOCAP_WORDS; break;
      case NVE_AUTOFILL_HINT_EMAIL: case NVE_AUTOFILL_HINT_USERNAME: case NVE_AUTOFILL_HINT_CURRENT_PASSWORD:
      case NVE_AUTOFILL_HINT_NEW_PASSWORD: case NVE_AUTOFILL_HINT_ONE_TIME_CODE: case NVE_AUTOFILL_HINT_TEL:
      case NVE_AUTOFILL_HINT_POSTAL_CODE: case NVE_AUTOFILL_HINT_CC_NUMBER: case NVE_AUTOFILL_HINT_CC_EXP:
      case NVE_AUTOFILL_HINT_CC_CSC: o.autocap = NVE_APPLE_AUTOCAP_NONE; break;
      default: o.autocap = sec ? NVE_APPLE_AUTOCAP_NONE : NVE_APPLE_AUTOCAP_SENTENCES; break;
    }
  } else {
    o.autocap = (sec || nonProse) ? NVE_APPLE_AUTOCAP_NONE : NVE_APPLE_AUTOCAP_SENTENCES;
  }
  o.autocorrect = active ? NVE_APPLE_AUTOCORRECT_DEFAULT : ((expOff || sec || nonProse) ? NVE_APPLE_AUTOCORRECT_NO : NVE_APPLE_AUTOCORRECT_DEFAULT);
  return o;
}

BOOL nve_apple_should_allow_text_input_replacement(NSString *cur, NSRange r, NSString *rep, uint32_t maxLen, BOOL marked) {
  if (!maxLen || marked || !rep.length) return YES;
  NSString *base = cur ?: @"";
  if (r.location == NSNotFound || r.location > base.length || r.length > base.length - r.location || nve_graphemes(rep) > 1u) return YES;
  NSString *next = [base stringByReplacingCharactersInRange:r withString:rep];
  if (next.length <= maxLen) return YES;
  const uint32_t nc = nve_graphemes(next);
  return nc <= maxLen || nc < nve_graphemes(base);
}

#if TARGET_OS_OSX
NSTextContentType nve_apple_mac_content_type_for_autofill(bool has, uint8_t h) {
  if (!has || h == NVE_AUTOFILL_HINT_OFF) return nil;
  if (h == NVE_AUTOFILL_HINT_USERNAME) return NSTextContentTypeUsername;
  if (h == NVE_AUTOFILL_HINT_CURRENT_PASSWORD) return NSTextContentTypePassword;
  if (h == NVE_AUTOFILL_HINT_ONE_TIME_CODE) return NSTextContentTypeOneTimeCode;
  if (@available(macOS 14.0, *)) {
    switch (h) {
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
void nve_apple_apply_text_input_hints_mac(NSTextField *f, NveAppleTextInputHintsInput in) {
  if (f) f.contentType = nve_apple_mac_content_type_for_autofill(in.has_autofill, in.autofill_hint);
}
#elif (TARGET_OS_IOS || TARGET_OS_TV || TARGET_OS_VISION) && !TARGET_OS_WATCH
UITextContentType nve_apple_ui_content_type_for_autofill(bool has, uint8_t h) {
  if (!has || h == NVE_AUTOFILL_HINT_OFF) return nil;
  switch (h) {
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
    case NVE_AUTOFILL_HINT_CC_EXP: if (@available(iOS 17.0, tvOS 17.0, visionOS 1.0, *)) return UITextContentTypeCreditCardExpiration; return nil;
    case NVE_AUTOFILL_HINT_CC_CSC: if (@available(iOS 17.0, tvOS 17.0, visionOS 1.0, *)) return UITextContentTypeCreditCardSecurityCode; return nil;
    default: return nil;
  }
}
#if !TARGET_OS_TV
UIKeyboardType nve_apple_ui_keyboard_type(NveAppleKeyboardKind k) {
  static const UIKeyboardType kMap[] = {UIKeyboardTypeDefault, UIKeyboardTypeEmailAddress, UIKeyboardTypePhonePad, UIKeyboardTypeURL, UIKeyboardTypeNumberPad, UIKeyboardTypeDecimalPad, UIKeyboardTypeWebSearch};
  return (unsigned)k < 7u ? kMap[k] : UIKeyboardTypeDefault;
}
UIReturnKeyType nve_apple_ui_return_key_type(NveAppleReturnKey k) {
  return k == NVE_APPLE_RETURN_KEY_DEFAULT ? UIReturnKeyDefault : (k == NVE_APPLE_RETURN_KEY_SEARCH ? UIReturnKeySearch : UIReturnKeyDone);
}
UITextAutocapitalizationType nve_apple_ui_autocap_type(NveAppleAutocap k) {
  return k == NVE_APPLE_AUTOCAP_NONE ? UITextAutocapitalizationTypeNone : (k == NVE_APPLE_AUTOCAP_WORDS ? UITextAutocapitalizationTypeWords : UITextAutocapitalizationTypeSentences);
}
UITextAutocorrectionType nve_apple_ui_autocorrect_type(NveAppleAutocorrect k) {
  return k == NVE_APPLE_AUTOCORRECT_NO ? UITextAutocorrectionTypeNo : UITextAutocorrectionTypeDefault;
}
static void nve_apply_traits(id<UITextInputTraits> t, NveAppleResolvedTextInputHints h) {
  UITextContentType ct = nve_apple_ui_content_type_for_autofill(h.has_autofill, h.autofill_hint);
  const UIKeyboardType kb = nve_apple_ui_keyboard_type(h.keyboard);
  const UIReturnKeyType ret = nve_apple_ui_return_key_type(h.return_key);
  const UITextAutocapitalizationType ac = nve_apple_ui_autocap_type(h.autocap);
  const UITextAutocorrectionType ar = nve_apple_ui_autocorrect_type(h.autocorrect);
  const UITextSpellCheckingType sp = h.autocorrect == NVE_APPLE_AUTOCORRECT_NO ? UITextSpellCheckingTypeNo : UITextSpellCheckingTypeDefault;
  if (t.textContentType != ct) t.textContentType = ct;
  if (t.keyboardType != kb) t.keyboardType = kb;
  if (t.returnKeyType != ret) t.returnKeyType = ret;
  if (t.autocapitalizationType != ac) t.autocapitalizationType = ac;
  if (t.autocorrectionType != ar) t.autocorrectionType = ar;
  if (t.spellCheckingType != sp) t.spellCheckingType = sp;
  if (@available(iOS 17.0, tvOS 17.0, visionOS 1.0, *)) {
    const UITextInlinePredictionType pr = h.suppress_inline_prediction ? UITextInlinePredictionTypeNo : UITextInlinePredictionTypeDefault;
    if (t.inlinePredictionType != pr) t.inlinePredictionType = pr;
  }
}
void nve_apple_apply_text_input_hints_uikit(UIView *v, NveAppleTextInputHintsInput in) {
  if (!v) return;
  const NveAppleResolvedTextInputHints h = nve_apple_resolve_text_input_hints(in);
  if ([v isKindOfClass:[UITextField class]]) nve_apply_traits((UITextField *)v, h);
  else if ([v isKindOfClass:[UITextView class]]) nve_apply_traits((UITextView *)v, h);
}
#endif
#endif
