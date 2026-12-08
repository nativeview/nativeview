import Foundation
import NativeViewHost
import NativeViewSwiftUI
import NativeViewSwiftUITestSupport
import NativeViewTextInputApple
import XCTest
@testable import NativeViewTextInputSwiftUI

#if os(macOS)
import AppKit

final class NativeViewTextInputSwiftUISpansTests: XCTestCase {
    @MainActor
    func testMacTextViewAndTextFieldApplyPreserveSelectionImeGuardAndClearSpans() {
        let style = NvTextStyle(
            color: NvColor(Rgba(packed: Rgba.pack(20, 20, 20, 255))),
            fontSize: 15,
            fontWeight: 400,
            italic: false,
            align: .left,
            maxLines: 0,
            decoration: 0
        )
        let text = "Hi 👋 **bold** `code`"
        // Byte offsets: "Hi "(0..3), "👋"(3..7), " "(7..8), "**bold**"(8..16), " "(16..17), "`code`"(17..23)
        // UTF-16 offsets: "Hi "(0..3), "👋"(3..5), " "(5..6), "**bold**"(6..14), " "(14..15), "`code`"(15..21)
        let redRgba = Rgba.pack(220, 38, 38, 255)
        let bgRgba = Rgba.pack(254, 243, 199, 255)
        let spans = NvTextInputSpans(
            contentHash: 0x1234_5678,
            spans: [
                NvTextInputSpan(
                    startByte: 8, endByte: 16,
                    colorRgba: redRgba, backgroundRgba: 0,
                    fontWeight: 700, flags: [.italic, .underline]
                ),
                NvTextInputSpan(
                    startByte: 17, endByte: 23,
                    colorRgba: 0, backgroundRgba: bgRgba,
                    fontWeight: 0, flags: [.monospace, .strikethrough]
                ),
            ]
        )

        // 1. Multiline NSTextView: applies attributes, preserves selection, respects IME guard, clears cleanly.
        let tv = NvPlatformNSTextView(frame: NSRect(x: 0, y: 0, width: 320, height: 120))
        tv.string = text
        tv.setSelectedRange(NSRange(location: 8, length: 4))
        var applied: NvAppliedSpansState?

        // Active IME marked text must skip span mutation completely.
        nvApplyMacTextViewSpans(tv, style: style, spans: spans, hasMarked: true, appliedState: &applied)
        XCTAssertNil(applied)

        nvApplyMacTextViewSpans(tv, style: style, spans: spans, hasMarked: false, appliedState: &applied)
        XCTAssertEqual(tv.selectedRange(), NSRange(location: 8, length: 4), "caret/selection preserved")

        let storage = tv.textStorage!
        let boldAttrs = storage.attributes(at: 8, effectiveRange: nil)
        XCTAssertEqual(boldAttrs[.underlineStyle] as? Int, NSUnderlineStyle.single.rawValue)
        let fg = (boldAttrs[.foregroundColor] as? NSColor)?.usingColorSpace(.sRGB)
        XCTAssertNotNil(fg)
        XCTAssertEqual(Double(fg!.redComponent), 220.0 / 255.0, accuracy: 0.02)

        let codeAttrs = storage.attributes(at: 16, effectiveRange: nil)
        XCTAssertEqual(codeAttrs[.strikethroughStyle] as? Int, NSUnderlineStyle.single.rawValue)
        let bg = (codeAttrs[.backgroundColor] as? NSColor)?.usingColorSpace(.sRGB)
        XCTAssertNotNil(bg)
        XCTAssertEqual(Double(bg!.redComponent), 254.0 / 255.0, accuracy: 0.02)

        // Clearing spans removes span-only attributes and preserves selection.
        nvApplyMacTextViewSpans(tv, style: style, spans: nil, hasMarked: false, appliedState: &applied)
        XCTAssertEqual(tv.selectedRange(), NSRange(location: 8, length: 4))
        XCTAssertNil(storage.attributes(at: 8, effectiveRange: nil)[.underlineStyle])
        XCTAssertNil(storage.attributes(at: 16, effectiveRange: nil)[.backgroundColor])

        // 2. Single-line NSTextField & password suppression.
        let field = NSTextField(frame: NSRect(x: 0, y: 0, width: 320, height: 32))
        field.stringValue = text
        var fieldApplied: NvAppliedSpansState?
        nvApplyMacTextFieldSpans(field, editor: nil, style: style, spans: spans, secure: false, hasMarked: false, appliedState: &fieldApplied)
        let attrStr = field.attributedStringValue
        XCTAssertEqual(attrStr.attribute(.underlineStyle, at: 8, effectiveRange: nil) as? Int, NSUnderlineStyle.single.rawValue)
        XCTAssertNotNil(attrStr.attribute(.backgroundColor, at: 16, effectiveRange: nil))

        // Password field suppresses spans completely.
        let secureField = NSSecureTextField(frame: NSRect(x: 0, y: 0, width: 320, height: 32))
        secureField.stringValue = text
        var secApplied: NvAppliedSpansState?
        nvApplyMacTextFieldSpans(secureField, editor: nil, style: style, spans: spans, secure: true, hasMarked: false, appliedState: &secApplied)
        XCTAssertEqual(secApplied?.hasSpans, false)
        XCTAssertNil(secureField.attributedStringValue.attribute(.underlineStyle, at: 8, effectiveRange: nil))

        // NvTextInputProps initializer also clears spansResourceId when secure == true.
        let secProps = NvTextInputProps(
            value: "secret", placeholder: "", secure: true, multiline: false,
            readOnly: false, disabled: false, inputKind: .password, spansResourceId: 42
        )
        XCTAssertEqual(secProps.spansResourceId, 0)

        // 3. Finding #5: alpha == 0 with non-zero RGB must NOT override foreground or paint background.
        let zeroAlphaAttrs = nvMacSpanAttributes(
            span: NvTextInputSpan(startByte: 0, endByte: 2, colorRgba: 0x0011_2233, backgroundRgba: 0x00AA_BBCC, fontWeight: 700),
            baseStyle: style
        )
        XCTAssertNil(zeroAlphaAttrs[.foregroundColor])
        XCTAssertNil(zeroAlphaAttrs[.backgroundColor])
        XCTAssertNotNil(zeroAlphaAttrs[.font])

        // 4. Finding #6: `NvTextInputDescriptor` equality changes when spans mutate under the same resource ID.
        let sameProps = NvTextInputProps(
            value: text, placeholder: "", secure: false, multiline: true,
            readOnly: false, disabled: false, inputKind: .text, spansResourceId: 77
        )
        let spansA = NvTextInputSpans.decode(NvTextInputSpans.encode([
            NvTextInputSpan(startByte: 0, endByte: 2, colorRgba: redRgba),
        ]))
        let spansB = NvTextInputSpans.decode(NvTextInputSpans.encode([
            NvTextInputSpan(startByte: 0, endByte: 2, colorRgba: bgRgba),
        ]))
        let descA = NvTextInputDescriptor(
            id: NodeId(raw: 2), frame: CGRect(x: 0, y: 0, width: 200, height: 60),
            visibleClip: nil, props: sameProps, style: style, opacity: 1,
            accessibilityLabel: "", accessibilityHint: nil, spans: spansA
        )
        let descB = NvTextInputDescriptor(
            id: NodeId(raw: 2), frame: CGRect(x: 0, y: 0, width: 200, height: 60),
            visibleClip: nil, props: sameProps, style: style, opacity: 1,
            accessibilityLabel: "", accessibilityHint: nil, spans: spansB
        )
        XCTAssertNotEqual(descA, descB, "in-place spans mutation under same resource ID must break descriptor equality")

        // 5. Finding #14a: nil -> nil fast-path on `nvApplyMacTextViewSpans` avoids rewriting textStorage.
        let plainTv = NvPlatformNSTextView(frame: NSRect(x: 0, y: 0, width: 200, height: 60))
        plainTv.string = "plain"
        plainTv.textStorage?.addAttribute(.underlineStyle, value: NSUnderlineStyle.single.rawValue, range: NSRange(location: 0, length: 5))
        var plainApplied: NvAppliedSpansState?
        nvApplyMacTextViewSpans(plainTv, style: style, spans: nil, hasMarked: false, appliedState: &plainApplied)
        XCTAssertEqual(plainApplied?.hasSpans, false)
        XCTAssertEqual(
            plainTv.textStorage?.attribute(.underlineStyle, at: 0, effectiveRange: nil) as? Int,
            NSUnderlineStyle.single.rawValue,
            "nil->nil fast-path must not touch textStorage when no spans were previously active"
        )
    }
}

#endif
