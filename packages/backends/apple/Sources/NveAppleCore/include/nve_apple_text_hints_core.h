#ifndef NVE_APPLE_TEXT_HINTS_CORE_H
#define NVE_APPLE_TEXT_HINTS_CORE_H

#include <TargetConditionals.h>
#include <stdbool.h>
#include <stdint.h>

#ifdef __OBJC__
#import <Foundation/Foundation.h>
#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#elif (TARGET_OS_IOS || TARGET_OS_TV || TARGET_OS_VISION) && !TARGET_OS_WATCH
#import <UIKit/UIKit.h>
#endif
#endif

#ifdef __cplusplus
extern "C" {
#endif

typedef enum NveAppleKeyboardKind { NVE_APPLE_KEYBOARD_DEFAULT = 0, NVE_APPLE_KEYBOARD_EMAIL = 1, NVE_APPLE_KEYBOARD_PHONE = 2, NVE_APPLE_KEYBOARD_URL = 3, NVE_APPLE_KEYBOARD_NUMBER_PAD = 4, NVE_APPLE_KEYBOARD_DECIMAL_PAD = 5, NVE_APPLE_KEYBOARD_WEB_SEARCH = 6 } NveAppleKeyboardKind;
typedef enum NveAppleReturnKey { NVE_APPLE_RETURN_KEY_DEFAULT = 0, NVE_APPLE_RETURN_KEY_SEARCH = 1, NVE_APPLE_RETURN_KEY_DONE = 2 } NveAppleReturnKey;
typedef enum NveAppleAutocap { NVE_APPLE_AUTOCAP_NONE = 0, NVE_APPLE_AUTOCAP_WORDS = 1, NVE_APPLE_AUTOCAP_SENTENCES = 2 } NveAppleAutocap;
typedef enum NveAppleAutocorrect { NVE_APPLE_AUTOCORRECT_DEFAULT = 0, NVE_APPLE_AUTOCORRECT_NO = 1 } NveAppleAutocorrect;

typedef struct NveAppleTextInputHintsInput { uint8_t input_kind, input_mode, autofill_hint; bool has_autofill, secure_text_entry, multiline; } NveAppleTextInputHintsInput;
typedef struct NveAppleResolvedTextInputHints { uint8_t effective_input_mode, autofill_hint; bool has_autofill; NveAppleKeyboardKind keyboard; NveAppleReturnKey return_key; NveAppleAutocap autocap; NveAppleAutocorrect autocorrect; bool suppress_inline_prediction; } NveAppleResolvedTextInputHints;

NveAppleResolvedTextInputHints nve_apple_resolve_text_input_hints(NveAppleTextInputHintsInput input);

#ifdef __OBJC__
BOOL nve_apple_should_allow_text_input_replacement(
    NSString * _Nullable current, NSRange range, NSString * _Nullable replacement,
    uint32_t max_length, BOOL has_marked_text);

#if TARGET_OS_OSX
NSTextContentType _Nullable nve_apple_mac_content_type_for_autofill(bool has_autofill, uint8_t autofill_hint);
void nve_apple_apply_text_input_hints_mac(NSTextField * _Nullable field, NveAppleTextInputHintsInput input);
#elif (TARGET_OS_IOS || TARGET_OS_TV || TARGET_OS_VISION) && !TARGET_OS_WATCH
UITextContentType _Nullable nve_apple_ui_content_type_for_autofill(bool has_autofill, uint8_t autofill_hint);
#if !TARGET_OS_TV
UIKeyboardType nve_apple_ui_keyboard_type(NveAppleKeyboardKind kind);
UIReturnKeyType nve_apple_ui_return_key_type(NveAppleReturnKey kind);
UITextAutocapitalizationType nve_apple_ui_autocap_type(NveAppleAutocap kind);
UITextAutocorrectionType nve_apple_ui_autocorrect_type(NveAppleAutocorrect kind);
void nve_apple_apply_text_input_hints_uikit(UIView * _Nullable view, NveAppleTextInputHintsInput input);
#endif
#endif
#endif

#ifdef __cplusplus
}
#endif

#endif /* NVE_APPLE_TEXT_HINTS_CORE_H */
