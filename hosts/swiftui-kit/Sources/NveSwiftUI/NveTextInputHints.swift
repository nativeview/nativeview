import Foundation
import NveHost

#if os(macOS)
import AppKit
#elseif canImport(UIKit) && !os(watchOS)
import UIKit
#endif

/// Portable resolved virtual-keyboard classification testable across macOS and iOS.
public enum NveResolvedKeyboardKind: Equatable, Sendable {
    case `default`, email, phone, url, numberPad, decimalPad, webSearch
}

public enum NveResolvedReturnKey: Equatable, Sendable {
    case `default`, search, done
}

public enum NveResolvedAutocap: Equatable, Sendable {
    case none, words, sentences
}

public enum NveResolvedAutocorrect: Equatable, Sendable {
    case `default`, no
}

/// Resolved cross-platform input traits derived directly from generated `NveAutofillHint`,
/// `NveInputMode`, `NveInputKind`, `secure`, and `multiline` (zero raw string roundtrips).
public struct NveResolvedInputHints: Equatable, Sendable {
    public let effectiveMode: NveInputMode
    public let autofill: NveAutofillHint?
    public let keyboard: NveResolvedKeyboardKind
    public let returnKey: NveResolvedReturnKey
    public let autocap: NveResolvedAutocap
    public let autocorrect: NveResolvedAutocorrect
    public let suppressInlinePrediction: Bool
}

public enum NveTextInputHints {
    /// Resolves `inputMode` (preferred) -> `inputKind` (fallback) + `secure` + `multiline` + `autofill`.
    public static func resolve(_ props: NveTextInputProps) -> NveResolvedInputHints {
        let mode: NveInputMode
        if props.inputMode != .text {
            mode = props.inputMode
        } else {
            switch props.inputKind {
            case .email: mode = .email
            case .tel: mode = .tel
            case .url: mode = .url
            case .number: mode = .decimal
            case .search: mode = .search
            default: mode = .text
            }
        }

        let isSecure = props.secure || props.inputKind == .password
        let keyboard: NveResolvedKeyboardKind
        if isSecure {
            switch mode {
            case .numeric, .decimal, .tel:
                keyboard = .numberPad
            default:
                keyboard = .default
            }
        } else {
            switch mode {
            case .email: keyboard = .email
            case .tel: keyboard = .phone
            case .url: keyboard = .url
            case .numeric: keyboard = .numberPad
            case .decimal: keyboard = .decimalPad
            case .search: keyboard = .webSearch
            case .text: keyboard = .default
            }
        }

        let returnKey: NveResolvedReturnKey
        if props.multiline {
            returnKey = .default
        } else if mode == .search || props.inputKind == .search {
            returnKey = .search
        } else {
            returnKey = .done
        }

        let explicitOff = props.autofill == .off
        let hasActiveHint = props.autofill != nil && props.autofill != .off

        let autocap: NveResolvedAutocap
        switch props.autofill {
        case .name?, .givenName?, .familyName?, .streetAddress?, .country?:
            autocap = isSecure ? .none : .words
        case .email?, .username?, .currentPassword?, .newPassword?, .oneTimeCode?,
             .tel?, .postalCode?, .ccNumber?, .ccExp?, .ccCsc?:
            autocap = .none
        case .off?, nil:
            switch mode {
            case .email, .url, .tel, .numeric, .decimal:
                autocap = .none
            default:
                autocap = isSecure ? .none : .sentences
            }
        }

        // Never disable autocorrection when an active autofill hint is set so iOS QuickType
        // suggestions (SMS OTP, email, credit card, address, name, password) remain visible.
        // Explicit `.off` suppresses autocorrect/spellcheck/inline prediction, while absent `nil`
        // keeps default prose autocorrection on plain text fields.
        let autocorrect: NveResolvedAutocorrect
        if hasActiveHint {
            autocorrect = .default
        } else if explicitOff || isSecure || mode == .email || mode == .url || mode == .tel || mode == .numeric || mode == .decimal {
            autocorrect = .no
        } else {
            autocorrect = .default
        }

        return NveResolvedInputHints(
            effectiveMode: mode,
            autofill: props.autofill,
            keyboard: keyboard,
            returnKey: returnKey,
            autocap: autocap,
            autocorrect: autocorrect,
            suppressInlinePrediction: explicitOff
        )
    }

    /// Grapheme-safe `maxLength` guard for `shouldChangeCharactersIn` / `shouldChangeTextIn`.
    /// Permits active IME marked text, deletion, shrinking edits, and multi-grapheme pastes /
    /// autofills (which `NveControlledTextState.processNativeEdit` truncates cleanly to
    /// `maxLength` graphemes).
    public static func shouldAllowReplacement(
        current: String,
        range: NSRange,
        replacement: String,
        maxLength: Int,
        hasMarkedText: Bool
    ) -> Bool {
        guard maxLength > 0, !hasMarkedText, !replacement.isEmpty else { return true }
        let ns = current as NSString
        guard range.location != NSNotFound, range.location <= ns.length,
              range.length <= ns.length - range.location
        else { return true }
        if replacement.count > 1 { return true }
        let proposed = ns.replacingCharacters(in: range, with: replacement)
        let nextCount = proposed.count
        if nextCount <= maxLength { return true }
        return nextCount < current.count
    }

    #if os(macOS)
    /// Maps generated `NveAutofillHint` to AppKit `NSTextContentType` (availability-guarded for macOS 13+).
    public static func macContentType(for hint: NveAutofillHint?) -> NSTextContentType? {
        guard let hint else { return nil }
        switch hint {
        case .off: return nil
        case .username: return .username
        case .currentPassword: return .password
        case .oneTimeCode: return .oneTimeCode
        default: break
        }
        if #available(macOS 14.0, *) {
            switch hint {
            case .name: return .name
            case .givenName: return .givenName
            case .familyName: return .familyName
            case .email: return .emailAddress
            case .newPassword: return .newPassword
            case .tel: return .telephoneNumber
            case .streetAddress: return .fullStreetAddress
            case .postalCode: return .postalCode
            case .country: return .countryName
            case .ccNumber: return .creditCardNumber
            case .ccExp: return .creditCardExpiration
            case .ccCsc: return .creditCardSecurityCode
            case .off, .username, .currentPassword, .oneTimeCode: return nil
            }
        }
        return nil
    }
    #elseif canImport(UIKit) && !os(watchOS)
    /// Maps generated `NveAutofillHint` directly to UIKit `UITextContentType` (never raw-string init).
    public static func uiContentType(for hint: NveAutofillHint?) -> UITextContentType? {
        guard let hint else { return nil }
        switch hint {
        case .off: return nil
        case .name: return .name
        case .givenName: return .givenName
        case .familyName: return .familyName
        case .email: return .emailAddress
        case .username: return .username
        case .currentPassword: return .password
        case .newPassword: return .newPassword
        case .oneTimeCode: return .oneTimeCode
        case .tel: return .telephoneNumber
        case .streetAddress: return .fullStreetAddress
        case .postalCode: return .postalCode
        case .country: return .countryName
        case .ccNumber: return .creditCardNumber
        case .ccExp:
            if #available(iOS 17.0, tvOS 17.0, visionOS 1.0, *) {
                return .creditCardExpiration
            }
            return nil
        case .ccCsc:
            if #available(iOS 17.0, tvOS 17.0, visionOS 1.0, *) {
                return .creditCardSecurityCode
            }
            return nil
        }
    }

    #if !os(tvOS)
    public static func uiKeyboardType(for kind: NveResolvedKeyboardKind) -> UIKeyboardType {
        switch kind {
        case .email: return .emailAddress
        case .phone: return .phonePad
        case .url: return .URL
        case .numberPad: return .numberPad
        case .decimalPad: return .decimalPad
        case .webSearch: return .webSearch
        case .default: return .default
        }
    }

    public static func uiReturnKeyType(for kind: NveResolvedReturnKey) -> UIReturnKeyType {
        switch kind {
        case .default: return .default
        case .search: return .search
        case .done: return .done
        }
    }

    public static func uiAutocapType(for kind: NveResolvedAutocap) -> UITextAutocapitalizationType {
        switch kind {
        case .none: return .none
        case .words: return .words
        case .sentences: return .sentences
        }
    }

    public static func uiAutocorrectType(for kind: NveResolvedAutocorrect) -> UITextAutocorrectionType {
        switch kind {
        case .no: return .no
        case .default: return .default
        }
    }

    public static func apply(props: NveTextInputProps, to field: UITextField) {
        let h = resolve(props)
        let ct = uiContentType(for: h.autofill)
        if field.textContentType != ct { field.textContentType = ct }
        let kb = uiKeyboardType(for: h.keyboard)
        if field.keyboardType != kb { field.keyboardType = kb }
        let ret = uiReturnKeyType(for: h.returnKey)
        if field.returnKeyType != ret { field.returnKeyType = ret }
        let acap = uiAutocapType(for: h.autocap)
        if field.autocapitalizationType != acap { field.autocapitalizationType = acap }
        let acorr = uiAutocorrectType(for: h.autocorrect)
        if field.autocorrectionType != acorr { field.autocorrectionType = acorr }
        let spell: UITextSpellCheckingType = h.autocorrect == .no ? .no : .default
        if field.spellCheckingType != spell { field.spellCheckingType = spell }
        if #available(iOS 17.0, tvOS 17.0, visionOS 1.0, *) {
            let pred: UITextInlinePredictionType = h.suppressInlinePrediction ? .no : .default
            if field.inlinePredictionType != pred { field.inlinePredictionType = pred }
        }
    }

    public static func apply(props: NveTextInputProps, to tv: UITextView) {
        let h = resolve(props)
        let ct = uiContentType(for: h.autofill)
        if tv.textContentType != ct { tv.textContentType = ct }
        let kb = uiKeyboardType(for: h.keyboard)
        if tv.keyboardType != kb { tv.keyboardType = kb }
        let ret = uiReturnKeyType(for: h.returnKey)
        if tv.returnKeyType != ret { tv.returnKeyType = ret }
        let acap = uiAutocapType(for: h.autocap)
        if tv.autocapitalizationType != acap { tv.autocapitalizationType = acap }
        let acorr = uiAutocorrectType(for: h.autocorrect)
        if tv.autocorrectionType != acorr { tv.autocorrectionType = acorr }
        let spell: UITextSpellCheckingType = h.autocorrect == .no ? .no : .default
        if tv.spellCheckingType != spell { tv.spellCheckingType = spell }
        if #available(iOS 17.0, tvOS 17.0, visionOS 1.0, *) {
            let pred: UITextInlinePredictionType = h.suppressInlinePrediction ? .no : .default
            if tv.inlinePredictionType != pred { tv.inlinePredictionType = pred }
        }
    }
    #endif
    #endif
}
