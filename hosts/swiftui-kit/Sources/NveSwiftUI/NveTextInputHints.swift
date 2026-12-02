import Foundation
import NveAppleCore
import NveHost

#if os(macOS)
import AppKit
#elseif canImport(UIKit) && !os(watchOS)
import UIKit
#endif

public enum NveResolvedKeyboardKind: UInt8, Equatable, Sendable {
    case `default` = 0, email = 1, phone = 2, url = 3, numberPad = 4, decimalPad = 5, webSearch = 6
}

public enum NveResolvedReturnKey: UInt8, Equatable, Sendable {
    case `default` = 0, search = 1, done = 2
}

public enum NveResolvedAutocap: UInt8, Equatable, Sendable {
    case none = 0, words = 1, sentences = 2
}

public enum NveResolvedAutocorrect: UInt8, Equatable, Sendable {
    case `default` = 0, no = 1
}

public struct NveResolvedInputHints: Equatable, Sendable {
    public let effectiveMode: NveInputMode
    public let autofill: NveAutofillHint?
    public let keyboard: NveResolvedKeyboardKind
    public let returnKey: NveResolvedReturnKey
    public let autocap: NveResolvedAutocap
    public let autocorrect: NveResolvedAutocorrect
    public let suppressInlinePrediction: Bool
}

/// Thin Swift wrapper over `NveAppleCore`'s unified TextInput hints resolver and trait applier.
public enum NveTextInputHints {
    private static func coreInput(_ p: NveTextInputProps) -> NveAppleTextInputHintsInput {
        NveAppleTextInputHintsInput(
            input_kind: UInt8(clamping: p.inputKind.rawValue),
            input_mode: UInt8(clamping: p.inputMode.rawValue),
            autofill_hint: UInt8(clamping: p.autofill?.rawValue ?? 0),
            has_autofill: p.autofill != nil,
            secure_text_entry: p.secure,
            multiline: p.multiline
        )
    }

    public static func resolve(_ props: NveTextInputProps) -> NveResolvedInputHints {
        let r = nve_apple_resolve_text_input_hints(coreInput(props))
        return NveResolvedInputHints(
            effectiveMode: NveInputMode(rawValue: UInt32(r.effective_input_mode)) ?? .text,
            autofill: r.has_autofill ? NveAutofillHint(rawValue: UInt32(r.autofill_hint)) : nil,
            keyboard: NveResolvedKeyboardKind(rawValue: UInt8(r.keyboard.rawValue)) ?? .default,
            returnKey: NveResolvedReturnKey(rawValue: UInt8(r.return_key.rawValue)) ?? .done,
            autocap: NveResolvedAutocap(rawValue: UInt8(r.autocap.rawValue)) ?? .sentences,
            autocorrect: NveResolvedAutocorrect(rawValue: UInt8(r.autocorrect.rawValue)) ?? .default,
            suppressInlinePrediction: r.suppress_inline_prediction
        )
    }

    public static func shouldAllowReplacement(
        current: String,
        range: NSRange,
        replacement: String,
        maxLength: Int,
        hasMarkedText: Bool
    ) -> Bool {
        nve_apple_should_allow_text_input_replacement(
            current, range, replacement, UInt32(clamping: max(0, maxLength)), hasMarkedText
        )
    }

    #if os(macOS)
    public static func macContentType(for hint: NveAutofillHint?) -> NSTextContentType? {
        nve_apple_mac_content_type_for_autofill(hint != nil, UInt8(clamping: hint?.rawValue ?? 0))
    }
    #elseif canImport(UIKit) && !os(watchOS)
    public static func uiContentType(for hint: NveAutofillHint?) -> UITextContentType? {
        nve_apple_ui_content_type_for_autofill(hint != nil, UInt8(clamping: hint?.rawValue ?? 0))
    }

    #if !os(tvOS)
    public static func uiKeyboardType(for kind: NveResolvedKeyboardKind) -> UIKeyboardType {
        nve_apple_ui_keyboard_type(NveAppleKeyboardKind(rawValue: UInt32(kind.rawValue)))
    }

    public static func uiReturnKeyType(for kind: NveResolvedReturnKey) -> UIReturnKeyType {
        nve_apple_ui_return_key_type(NveAppleReturnKey(rawValue: UInt32(kind.rawValue)))
    }

    public static func uiAutocapType(for kind: NveResolvedAutocap) -> UITextAutocapitalizationType {
        nve_apple_ui_autocap_type(NveAppleAutocap(rawValue: UInt32(kind.rawValue)))
    }

    public static func uiAutocorrectType(for kind: NveResolvedAutocorrect) -> UITextAutocorrectionType {
        nve_apple_ui_autocorrect_type(NveAppleAutocorrect(rawValue: UInt32(kind.rawValue)))
    }

    public static func apply(props: NveTextInputProps, to field: UITextField) {
        nve_apple_apply_text_input_hints_uikit(field, coreInput(props))
    }

    public static func apply(props: NveTextInputProps, to tv: UITextView) {
        nve_apple_apply_text_input_hints_uikit(tv, coreInput(props))
    }
    #endif
    #endif
}
