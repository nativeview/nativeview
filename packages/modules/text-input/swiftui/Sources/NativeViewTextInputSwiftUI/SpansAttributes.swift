import CoreGraphics
import CoreText
import Foundation
import NativeViewHost
import NativeViewSwiftUI
import NativeViewTextInputApple

#if os(macOS)
import AppKit
#elseif canImport(UIKit) && !os(watchOS) && !os(tvOS)
import UIKit
#endif

/// Cache key tracking whether a text input's attributed spans need re-application.
internal struct NvAppliedSpansState: Equatable {
    var text: String
    var spansHash: UInt64?
    var hasSpans: Bool
    var style: NvTextStyle
}

@MainActor
internal func resolveTextInputSpans(
    resourceId: UInt32,
    secure: Bool,
    store: NvSceneStore
) -> NvTextInputSpans? {
    guard !secure, resourceId != 0,
          let bytes = store.flatResource(resourceId, kind: NvTextInputTables.TextInput.spansResourceKind),
          let decoded = NvTextInputSpans.decode(bytes),
          !decoded.spans.isEmpty
    else { return nil }
    return decoded
}

@MainActor
internal func resolveEffectiveSpans(
    descriptor: NvTextInputDescriptor,
    store: NvSceneStore
) -> NvTextInputSpans? {
    guard !descriptor.props.secure else { return nil }
    if let spans = descriptor.spans { return spans }
    return resolveTextInputSpans(
        resourceId: descriptor.props.spansResourceId,
        secure: false,
        store: store
    )
}

#if os(macOS)

@MainActor
internal func nvMacFont(for style: NvTextStyle, weightOverride: UInt16 = 0, italicOverride: Bool = false, monospace: Bool = false) -> NSFont {
    let effWeight = weightOverride > 0 ? weightOverride : style.fontWeight
    let effItalic = italicOverride || style.italic
    let effFamily = monospace ? "monospace" : style.fontFamily
    if let ct = NvTypographyEngine.shared.font(
        size: style.fontSize, weight: effWeight, italic: effItalic, family: effFamily)
    {
        return ct as NSFont
    }
    if monospace {
        return NSFont.monospacedSystemFont(ofSize: style.fontSize, weight: .regular)
    }
    return NSFont.systemFont(ofSize: style.fontSize)
}

@MainActor
internal func nvMacColor(for c: NvColor?) -> NSColor {
    guard let c else { return .labelColor }
    return NSColor(srgbRed: c.red, green: c.green, blue: c.blue, alpha: c.alpha)
}

@MainActor
internal func nvMacBaseAttributes(style: NvTextStyle) -> [NSAttributedString.Key: Any] {
    let para = NSMutableParagraphStyle()
    para.alignment = NvSelectableTextBuilder.alignment(style.align)
    return [
        .font: nvMacFont(for: style),
        .foregroundColor: nvMacColor(for: style.color),
        .paragraphStyle: para,
    ]
}

@MainActor
internal func nvMacSpanAttributes(span: NvTextInputSpan, baseStyle: NvTextStyle) -> [NSAttributedString.Key: Any] {
    var attrs: [NSAttributedString.Key: Any] = [:]
    if span.hasColor, let c = NvColor(Rgba(packed: span.colorRgba)) {
        attrs[.foregroundColor] = nvMacColor(for: c)
    }
    if span.hasBackground, let bg = NvColor(Rgba(packed: span.backgroundRgba)) {
        attrs[.backgroundColor] = nvMacColor(for: bg)
    }
    let hasMono = span.flags.contains(.monospace)
    let hasItalic = span.flags.contains(.italic)
    if span.fontWeight != 0 || hasItalic || hasMono {
        attrs[.font] = nvMacFont(
            for: baseStyle,
            weightOverride: span.fontWeight,
            italicOverride: hasItalic,
            monospace: hasMono
        )
    }
    if span.flags.contains(.underline) {
        attrs[.underlineStyle] = NSUnderlineStyle.single.rawValue
    }
    if span.flags.contains(.strikethrough) {
        attrs[.strikethroughStyle] = NSUnderlineStyle.single.rawValue
    }
    return attrs
}

@MainActor
internal func nvBuildMacAttributedString(
    text: String,
    style: NvTextStyle,
    spans: NvTextInputSpans?
) -> NSAttributedString {
    let attr = NSMutableAttributedString(string: text, attributes: nvMacBaseAttributes(style: style))
    guard let spans, !spans.spans.isEmpty, !text.isEmpty else { return attr }
    for mapped in spans.mapToUtf16Ranges(in: text) {
        let spanAttrs = nvMacSpanAttributes(span: mapped.span, baseStyle: style)
        if !spanAttrs.isEmpty {
            attr.addAttributes(spanAttrs, range: mapped.range)
        }
    }
    return attr
}

@MainActor
internal func nvApplyMacTextViewSpans(
    _ tv: NSTextView,
    style: NvTextStyle,
    spans: NvTextInputSpans?,
    hasMarked: Bool,
    appliedState: inout NvAppliedSpansState?
) {
    guard !hasMarked else { return }
    let text = tv.string
    let nextState = NvAppliedSpansState(
        text: text,
        spansHash: spans?.contentHash,
        hasSpans: spans != nil,
        style: style
    )
    if appliedState == nextState { return }
    if spans == nil && appliedState?.hasSpans != true {
        appliedState = nextState
        return
    }
    let baseAttrs = nvMacBaseAttributes(style: style)
    let utf16Len = (text as NSString).length
    if utf16Len > 0, let storage = tv.textStorage {
        let prevSel = tv.selectedRange()
        storage.beginEditing()
        storage.setAttributes(baseAttrs, range: NSRange(location: 0, length: utf16Len))
        if let spans {
            for mapped in spans.mapToUtf16Ranges(in: text) {
                let spanAttrs = nvMacSpanAttributes(span: mapped.span, baseStyle: style)
                if !spanAttrs.isEmpty {
                    storage.addAttributes(spanAttrs, range: mapped.range)
                }
            }
        }
        storage.endEditing()
        let loc = min(prevSel.location, utf16Len)
        tv.setSelectedRange(NSRange(location: loc, length: min(prevSel.length, utf16Len - loc)))
    }
    tv.typingAttributes = baseAttrs
    appliedState = nextState
}

@MainActor
internal func nvApplyMacTextFieldSpans(
    _ field: NSTextField,
    editor: NSTextView?,
    style: NvTextStyle,
    spans: NvTextInputSpans?,
    secure: Bool,
    hasMarked: Bool,
    appliedState: inout NvAppliedSpansState?
) {
    guard !hasMarked else { return }
    let effectiveSpans = secure ? nil : spans
    let text = field.stringValue
    let nextState = NvAppliedSpansState(
        text: text,
        spansHash: effectiveSpans?.contentHash,
        hasSpans: effectiveSpans != nil,
        style: style
    )
    if appliedState == nextState { return }
    if effectiveSpans == nil && appliedState?.hasSpans != true {
        appliedState = nextState
        return
    }
    let baseAttrs = nvMacBaseAttributes(style: style)
    if let editor, let storage = editor.textStorage {
        let utf16Len = (editor.string as NSString).length
        let prevSel = editor.selectedRange()
        if utf16Len > 0 {
            storage.beginEditing()
            storage.setAttributes(baseAttrs, range: NSRange(location: 0, length: utf16Len))
            if let effectiveSpans {
                for mapped in effectiveSpans.mapToUtf16Ranges(in: editor.string) {
                    let spanAttrs = nvMacSpanAttributes(span: mapped.span, baseStyle: style)
                    if !spanAttrs.isEmpty {
                        storage.addAttributes(spanAttrs, range: mapped.range)
                    }
                }
            }
            storage.endEditing()
            let loc = min(prevSel.location, utf16Len)
            editor.setSelectedRange(NSRange(location: loc, length: min(prevSel.length, utf16Len - loc)))
        }
        editor.typingAttributes = baseAttrs
    } else if let effectiveSpans {
        field.attributedStringValue = nvBuildMacAttributedString(text: text, style: style, spans: effectiveSpans)
    } else {
        field.stringValue = text
        field.font = nvMacFont(for: style)
        field.textColor = nvMacColor(for: style.color)
    }
    appliedState = nextState
}

#elseif canImport(UIKit) && !os(watchOS) && !os(tvOS)

@MainActor
internal func nvUiFont(for style: NvTextStyle, weightOverride: UInt16 = 0, italicOverride: Bool = false, monospace: Bool = false) -> UIFont {
    let effWeight = weightOverride > 0 ? weightOverride : style.fontWeight
    let effItalic = italicOverride || style.italic
    let effFamily = monospace ? "monospace" : style.fontFamily
    if let ct = NvTypographyEngine.shared.font(
        size: style.fontSize, weight: effWeight, italic: effItalic, family: effFamily)
    {
        return ct as UIFont
    }
    if monospace {
        return UIFont.monospacedSystemFont(ofSize: style.fontSize, weight: .regular)
    }
    return UIFont.systemFont(ofSize: style.fontSize)
}

@MainActor
internal func nvUiColor(for c: NvColor?) -> UIColor {
    guard let c else { return .label }
    return UIColor(red: c.red, green: c.green, blue: c.blue, alpha: c.alpha)
}

@MainActor
internal func nvUiBaseAttributes(style: NvTextStyle) -> [NSAttributedString.Key: Any] {
    let para = NSMutableParagraphStyle()
    para.alignment = NvSelectableTextBuilder.alignment(style.align)
    return [
        .font: nvUiFont(for: style),
        .foregroundColor: nvUiColor(for: style.color),
        .paragraphStyle: para,
    ]
}

@MainActor
internal func nvUiSpanAttributes(span: NvTextInputSpan, baseStyle: NvTextStyle) -> [NSAttributedString.Key: Any] {
    var attrs: [NSAttributedString.Key: Any] = [:]
    if span.hasColor, let c = NvColor(Rgba(packed: span.colorRgba)) {
        attrs[.foregroundColor] = nvUiColor(for: c)
    }
    if span.hasBackground, let bg = NvColor(Rgba(packed: span.backgroundRgba)) {
        attrs[.backgroundColor] = nvUiColor(for: bg)
    }
    let hasMono = span.flags.contains(.monospace)
    let hasItalic = span.flags.contains(.italic)
    if span.fontWeight != 0 || hasItalic || hasMono {
        attrs[.font] = nvUiFont(
            for: baseStyle,
            weightOverride: span.fontWeight,
            italicOverride: hasItalic,
            monospace: hasMono
        )
    }
    if span.flags.contains(.underline) {
        attrs[.underlineStyle] = NSUnderlineStyle.single.rawValue
    }
    if span.flags.contains(.strikethrough) {
        attrs[.strikethroughStyle] = NSUnderlineStyle.single.rawValue
    }
    return attrs
}

@MainActor
internal func nvBuildUiAttributedString(
    text: String,
    style: NvTextStyle,
    spans: NvTextInputSpans?
) -> NSAttributedString {
    let attr = NSMutableAttributedString(string: text, attributes: nvUiBaseAttributes(style: style))
    guard let spans, !spans.spans.isEmpty, !text.isEmpty else { return attr }
    for mapped in spans.mapToUtf16Ranges(in: text) {
        let spanAttrs = nvUiSpanAttributes(span: mapped.span, baseStyle: style)
        if !spanAttrs.isEmpty {
            attr.addAttributes(spanAttrs, range: mapped.range)
        }
    }
    return attr
}

@MainActor
internal func nvApplyUiTextViewSpans(
    _ tv: UITextView,
    style: NvTextStyle,
    spans: NvTextInputSpans?,
    hasMarked: Bool,
    appliedState: inout NvAppliedSpansState?
) {
    guard !hasMarked else { return }
    let text = tv.text ?? ""
    let nextState = NvAppliedSpansState(
        text: text,
        spansHash: spans?.contentHash,
        hasSpans: spans != nil,
        style: style
    )
    if appliedState == nextState { return }
    if spans == nil && appliedState?.hasSpans != true {
        appliedState = nextState
        return
    }
    let baseAttrs = nvUiBaseAttributes(style: style)
    let utf16Len = (text as NSString).length
    if utf16Len > 0 {
        let prevSel = tv.selectedRange
        tv.textStorage.beginEditing()
        tv.textStorage.setAttributes(baseAttrs, range: NSRange(location: 0, length: utf16Len))
        if let spans {
            for mapped in spans.mapToUtf16Ranges(in: text) {
                let spanAttrs = nvUiSpanAttributes(span: mapped.span, baseStyle: style)
                if !spanAttrs.isEmpty {
                    tv.textStorage.addAttributes(spanAttrs, range: mapped.range)
                }
            }
        }
        tv.textStorage.endEditing()
        let loc = min(prevSel.location, utf16Len)
        tv.selectedRange = NSRange(location: loc, length: min(prevSel.length, utf16Len - loc))
    }
    tv.typingAttributes = baseAttrs
    appliedState = nextState
}

@MainActor
internal func nvApplyUiTextFieldSpans(
    _ field: UITextField,
    style: NvTextStyle,
    spans: NvTextInputSpans?,
    secure: Bool,
    hasMarked: Bool,
    appliedState: inout NvAppliedSpansState?
) {
    guard !hasMarked else { return }
    let effectiveSpans = secure ? nil : spans
    let text = field.text ?? ""
    let nextState = NvAppliedSpansState(
        text: text,
        spansHash: effectiveSpans?.contentHash,
        hasSpans: effectiveSpans != nil,
        style: style
    )
    if appliedState == nextState { return }
    if effectiveSpans == nil && appliedState?.hasSpans != true {
        appliedState = nextState
        return
    }
    // Capture integer selection offsets BEFORE mutating `attributedText`/`text` (#8),
    // since mutation invalidates `UITextPosition` instances from the prior document snapshot.
    let prevOffsets: (Int, Int)? = field.selectedTextRange.map { prev in
        (
            field.offset(from: field.beginningOfDocument, to: prev.start),
            field.offset(from: field.beginningOfDocument, to: prev.end)
        )
    }
    if let effectiveSpans {
        field.attributedText = nvBuildUiAttributedString(text: text, style: style, spans: effectiveSpans)
    } else {
        field.text = text
        field.font = nvUiFont(for: style)
        field.textColor = nvUiColor(for: style.color)
    }
    if let (rawStart, rawEnd) = prevOffsets {
        let utf16Len = (text as NSString).length
        let sOff = max(0, min(rawStart, utf16Len))
        let eOff = max(sOff, min(rawEnd, utf16Len))
        if let s = field.position(from: field.beginningOfDocument, offset: sOff),
           let e = field.position(from: field.beginningOfDocument, offset: eOff)
        {
            field.selectedTextRange = field.textRange(from: s, to: e)
        }
    }
    appliedState = nextState
}

#endif
