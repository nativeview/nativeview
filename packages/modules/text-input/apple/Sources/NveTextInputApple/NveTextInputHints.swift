import Foundation

#if os(macOS)
import AppKit
#elseif canImport(UIKit) && !os(watchOS)
import UIKit
#endif

/// Platform-neutral input traits passed into ``NveTextInputHints/resolve(_:)``.
public struct NveTextInputHintInput: Equatable, Sendable {
    public let inputKind: NveInputKind
    public let inputMode: NveInputMode
    public let autofill: NveAutofillHint?
    public let secure: Bool
    public let multiline: Bool

    public init(
        inputKind: NveInputKind = .text,
        inputMode: NveInputMode = .text,
        autofill: NveAutofillHint? = nil,
        secure: Bool = false,
        multiline: Bool = false
    ) {
        self.inputKind = inputKind
        self.inputMode = inputMode
        self.autofill = autofill
        self.secure = secure
        self.multiline = multiline
    }
}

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

/// Single-source Apple text-input hint resolver and UIKit/AppKit trait mapper built solely from
/// generated ``NveInputKind``, ``NveInputMode``, and ``NveAutofillHint`` constants.
public enum NveTextInputHints {
    /// Resolves effective ``NveInputMode`` (`mode` wins when non-`.text`, else falls back to `kind`).
    public static func effectiveInputMode(mode: NveInputMode, kind: NveInputKind) -> NveInputMode {
        if mode != .text { return mode }
        switch kind {
        case .email: return .email
        case .tel: return .tel
        case .url: return .url
        case .number: return .decimal
        case .search: return .search
        case .text, .password, .date, .time, .hidden: return .text
        }
    }

    public static func resolve(_ input: NveTextInputHintInput) -> NveResolvedInputHints {
        let mode = effectiveInputMode(mode: input.inputMode, kind: input.inputKind)
        let isSecure = input.secure || input.inputKind == .password

        let keyboard: NveResolvedKeyboardKind
        if isSecure {
            switch mode {
            case .numeric, .decimal, .tel: keyboard = .numberPad
            case .text, .email, .url, .search: keyboard = .default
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

        let returnKey: NveResolvedReturnKey = input.multiline
            ? .default
            : ((mode == .search || input.inputKind == .search) ? .search : .done)

        let explicitOff = input.autofill == .off
        let activeAutofill: NveAutofillHint? = (input.autofill != nil && input.autofill != .off) ? input.autofill : nil
        let nonProse = (mode == .email || mode == .url || mode == .tel || mode == .numeric || mode == .decimal)

        let autocap: NveResolvedAutocap
        switch input.autofill {
        case .name, .givenName, .familyName, .streetAddress, .country:
            autocap = isSecure ? .none : .words
        case .email, .username, .currentPassword, .newPassword, .oneTimeCode,
             .tel, .postalCode, .ccNumber, .ccExp, .ccCsc:
            autocap = .none
        case .off, nil:
            autocap = (isSecure || nonProse) ? .none : .sentences
        }

        let autocorrect: NveResolvedAutocorrect = activeAutofill != nil
            ? .default
            : ((explicitOff || isSecure || nonProse) ? .no : .default)

        return NveResolvedInputHints(
            effectiveMode: mode,
            autofill: input.autofill,
            keyboard: keyboard,
            returnKey: returnKey,
            autocap: autocap,
            autocorrect: autocorrect,
            suppressInlinePrediction: explicitOff
        )
    }

    /// Grapheme-aware pre-edit `maxLength` guard matching Apple UIKit/AppKit delegate semantics.
    public static func shouldAllowReplacement(
        current: String,
        range: NSRange,
        replacement: String,
        maxLength: Int,
        hasMarkedText: Bool
    ) -> Bool {
        if maxLength <= 0 || hasMarkedText || replacement.isEmpty { return true }
        let nsCurrent = current as NSString
        if range.location == NSNotFound
            || range.location < 0
            || range.length < 0
            || range.location > nsCurrent.length
            || range.length > nsCurrent.length - range.location
            || replacement.count > 1
        {
            return true
        }
        let next = nsCurrent.replacingCharacters(in: range, with: replacement)
        if next.utf16.count <= maxLength { return true }
        let nextCount = next.count
        return nextCount <= maxLength || nextCount < current.count
    }

    #if os(macOS)
    public static func macContentType(for hint: NveAutofillHint?) -> NSTextContentType? {
        guard let hint else { return nil }
        switch hint {
        case .off: return nil
        case .username: return .username
        case .currentPassword: return .password
        case .oneTimeCode: return .oneTimeCode
        default:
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
    }

    @MainActor
    public static func apply(_ input: NveTextInputHintInput, to field: NSTextField) {
        field.contentType = macContentType(for: input.autofill)
    }
    #elseif canImport(UIKit) && !os(watchOS)
    public static func uiContentType(for hint: NveAutofillHint?) -> UITextContentType? {
        guard let hint else { return nil }
        switch hint {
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
            if #available(iOS 17.0, tvOS 17.0, visionOS 1.0, *) { return .creditCardExpiration }
            return nil
        case .ccCsc:
            if #available(iOS 17.0, tvOS 17.0, visionOS 1.0, *) { return .creditCardSecurityCode }
            return nil
        case .off: return nil
        }
    }

    #if !os(tvOS)
    public static func uiKeyboardType(for kind: NveResolvedKeyboardKind) -> UIKeyboardType {
        switch kind {
        case .default: return .default
        case .email: return .emailAddress
        case .phone: return .phonePad
        case .url: return .URL
        case .numberPad: return .numberPad
        case .decimalPad: return .decimalPad
        case .webSearch: return .webSearch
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
        case .default: return .default
        case .no: return .no
        }
    }

    @MainActor
    private static func applyResolved(_ h: NveResolvedInputHints, to traits: UITextInputTraits) {
        let ct = uiContentType(for: h.autofill)
        let kb = uiKeyboardType(for: h.keyboard)
        let ret = uiReturnKeyType(for: h.returnKey)
        let ac = uiAutocapType(for: h.autocap)
        let ar = uiAutocorrectType(for: h.autocorrect)
        let sp: UITextSpellCheckingType = h.autocorrect == .no ? .no : .default
        if let field = traits as? UITextField {
            if field.textContentType != ct { field.textContentType = ct }
            if field.keyboardType != kb { field.keyboardType = kb }
            if field.returnKeyType != ret { field.returnKeyType = ret }
            if field.autocapitalizationType != ac { field.autocapitalizationType = ac }
            if field.autocorrectionType != ar { field.autocorrectionType = ar }
            if field.spellCheckingType != sp { field.spellCheckingType = sp }
            if #available(iOS 17.0, visionOS 1.0, *) {
                let pr: UITextInlinePredictionType = h.suppressInlinePrediction ? .no : .default
                if field.inlinePredictionType != pr { field.inlinePredictionType = pr }
            }
        } else if let tv = traits as? UITextView {
            if tv.textContentType != ct { tv.textContentType = ct }
            if tv.keyboardType != kb { tv.keyboardType = kb }
            if tv.returnKeyType != ret { tv.returnKeyType = ret }
            if tv.autocapitalizationType != ac { tv.autocapitalizationType = ac }
            if tv.autocorrectionType != ar { tv.autocorrectionType = ar }
            if tv.spellCheckingType != sp { tv.spellCheckingType = sp }
            if #available(iOS 17.0, visionOS 1.0, *) {
                let pr: UITextInlinePredictionType = h.suppressInlinePrediction ? .no : .default
                if tv.inlinePredictionType != pr { tv.inlinePredictionType = pr }
            }
        }
    }

    @MainActor
    public static func apply(_ input: NveTextInputHintInput, to field: UITextField) {
        applyResolved(resolve(input), to: field)
    }

    @MainActor
    public static func apply(_ input: NveTextInputHintInput, to tv: UITextView) {
        applyResolved(resolve(input), to: tv)
    }
    #endif
    #endif
}
