import Foundation
import NativeViewHost
import NativeViewTextInputApple

public enum FieldPreset: UInt32, CaseIterable, Identifiable, Sendable {
    case plainText = 1
    case email = 2
    case password = 3
    case multiline = 4
    case styledSpans = 5

    public var id: UInt32 { rawValue }

    public var label: String {
        switch self {
        case .plainText: return "Plain Text"
        case .email: return "Email"
        case .password: return "Password"
        case .multiline: return "Multiline"
        case .styledSpans: return "Styled Spans"
        }
    }

    public var spec: PresetSpec {
        switch self {
        case .plainText:
            return PresetSpec(
                initialValue: "Ada Lovelace",
                placeholder: "Enter full name",
                inputKind: .text,
                inputMode: .text,
                autofill: .name,
                secure: false,
                multiline: false,
                readOnly: false,
                enableSpans: false
            )
        case .email:
            return PresetSpec(
                initialValue: "ada@nativeview.dev",
                placeholder: "name@example.com",
                inputKind: .email,
                inputMode: .email,
                autofill: .email,
                secure: false,
                multiline: false,
                readOnly: false,
                enableSpans: false
            )
        case .password:
            return PresetSpec(
                initialValue: "hunter2-secret",
                placeholder: "Enter passphrase",
                inputKind: .password,
                inputMode: .text,
                autofill: .currentPassword,
                secure: true,
                // Deliberately true to verify secure suppresses multiline.
                multiline: true,
                readOnly: false,
                enableSpans: false
            )
        case .multiline:
            return PresetSpec(
                initialValue: "Line 1: NativeView Engine\nLine 2: Zero-VDOM NodeStore\nLine 3: SwiftUI macOS parity",
                placeholder: "Write multiline notes...",
                inputKind: .text,
                inputMode: .text,
                autofill: nil,
                secure: false,
                multiline: true,
                readOnly: false,
                enableSpans: false
            )
        case .styledSpans:
            return PresetSpec(
                initialValue: "deploy nv.text_input @urgent old_api",
                placeholder: "Type deploy, nv.text_input, @urgent, old_api",
                inputKind: .text,
                inputMode: .text,
                autofill: nil,
                secure: false,
                multiline: false,
                readOnly: false,
                enableSpans: true
            )
        }
    }
}

public struct PresetSpec: Equatable, Sendable {
    public let initialValue: String
    public let placeholder: String
    public let inputKind: NativeViewTextInputApple.NvInputKind
    public let inputMode: NativeViewTextInputApple.NvInputMode
    public let autofill: NativeViewTextInputApple.NvAutofillHint?
    public let secure: Bool
    public let multiline: Bool
    public let readOnly: Bool
    public let enableSpans: Bool
}

public struct TextInputShowcaseConfig: Equatable, Sendable {
    public var preset: FieldPreset = .plainText
    public var value: String = ""
    public var placeholder: String = ""
    public var inputKind: NativeViewTextInputApple.NvInputKind = .text
    public var inputMode: NativeViewTextInputApple.NvInputMode = .text
    public var autofill: NativeViewTextInputApple.NvAutofillHint? = .name
    public var secure: Bool = false
    public var multiline: Bool = false
    public var readOnly: Bool = false
    public var enableSpans: Bool = false
    public var valueGen: UInt32 = 1

    public init(preset: FieldPreset = .plainText) {
        applyPreset(preset)
    }

    public var effectiveSecure: Bool {
        secure || inputKind == .password
    }

    public var effectiveMultiline: Bool {
        multiline && !effectiveSecure
    }

    public var effectiveModeLabel: String {
        if effectiveSecure { return "password (single-line)" }
        return effectiveMultiline ? "multiline" : "single-line"
    }

    public mutating func applyPreset(_ next: FieldPreset) {
        preset = next
        let s = next.spec
        value = s.initialValue
        placeholder = s.placeholder
        inputKind = s.inputKind
        inputMode = s.inputMode
        autofill = s.autofill
        secure = s.secure
        multiline = s.multiline
        readOnly = s.readOnly
        enableSpans = s.enableSpans
        valueGen &+= 1
    }

    public mutating func setSecure(_ on: Bool) {
        secure = on
        if on {
            inputKind = .password
        } else if inputKind == .password {
            inputKind = .text
        }
    }

    public mutating func resetValue() {
        value = preset.spec.initialValue
        valueGen &+= 1
    }

    public mutating func clearValue() {
        value = ""
        valueGen &+= 1
    }
}

public func packShowcaseRgba(_ r: UInt8, _ g: UInt8, _ b: UInt8, _ a: UInt8 = 255) -> UInt32 {
    UInt32(r) | (UInt32(g) << 8) | (UInt32(b) << 16) | (UInt32(a) << 24)
}

/// Builds canonical sorted non-overlapping `NvTextInputSpan`s for showcase keywords in `text`.
public func buildShowcaseSpans(for text: String) -> [NvTextInputSpan] {
    var raw: [NvTextInputSpan] = []

    func addToken(
        _ token: String,
        color: UInt32 = 0,
        bg: UInt32 = 0,
        weight: UInt16 = 0,
        flags: NvTextInputSpanFlags = []
    ) {
        guard let range = text.range(of: token) else { return }
        let start = text.utf8.distance(from: text.startIndex, to: range.lowerBound)
        let end = text.utf8.distance(from: text.startIndex, to: range.upperBound)
        guard start < end else { return }
        raw.append(NvTextInputSpan(
            startByte: UInt32(start),
            endByte: UInt32(end),
            colorRgba: color,
            backgroundRgba: bg,
            fontWeight: weight,
            flags: flags
        ))
    }

    addToken("deploy", color: packShowcaseRgba(14, 116, 144), weight: 700)
    addToken(
        "nv.text_input",
        color: packShowcaseRgba(250, 204, 21),
        bg: packShowcaseRgba(30, 41, 59),
        flags: [.monospace]
    )
    addToken(
        "@urgent",
        color: packShowcaseRgba(225, 29, 72),
        flags: [.italic, .underline]
    )
    addToken(
        "old_api",
        color: packShowcaseRgba(100, 116, 139),
        flags: [.strikethrough]
    )

    if raw.isEmpty, !text.isEmpty {
        let firstWordEnd = text.firstIndex(where: { $0.isWhitespace }) ?? text.endIndex
        let end = text.utf8.distance(from: text.startIndex, to: firstWordEnd)
        if end > 0 {
            raw.append(NvTextInputSpan(
                startByte: 0,
                endByte: UInt32(end),
                colorRgba: packShowcaseRgba(14, 116, 144),
                backgroundRgba: packShowcaseRgba(224, 242, 254),
                fontWeight: 700,
                flags: [.underline]
            ))
        }
    }

    raw.sort { a, b in
        a.startByte < b.startByte || (a.startByte == b.startByte && a.endByte < b.endByte)
    }
    var out: [NvTextInputSpan] = []
    var prevEnd: UInt32 = 0
    for s in raw {
        if s.startByte < s.endByte && (out.isEmpty || s.startByte >= prevEnd) {
            out.append(s)
            prevEnd = s.endByte
        }
    }
    return out
}
