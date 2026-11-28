import CNveAbi
import CoreGraphics
import Foundation
import NveHost
import XCTest
@testable import NveSwiftUI

#if os(macOS)
import AppKit
#endif

private func noApp(_ id: UInt32) -> UnsafeRawPointer? { nil }

final class NveMobileHintsInsetsSelectionTests: XCTestCase {
    private var m: MockRuntime { MockRuntime.shared }

    override func setUp() {
        super.setUp()
        MockRuntime.shared.reset()
    }

    func testAll16AutofillHintsAndQuickTypeAutocorrectRule() {
        for hint in NveAutofillHint.allCases {
            let props = NveTextInputProps(
                value: "", placeholder: "", secure: false, multiline: false,
                readOnly: false, disabled: false, inputKind: .text,
                inputMode: .text, autofill: hint, maxLength: 0
            )
            let resolved = NveTextInputHints.resolve(props)
            XCTAssertEqual(resolved.autofill, hint)
            if hint == .off {
                #if os(macOS)
                XCTAssertNil(NveTextInputHints.macContentType(for: hint))
                #endif
            } else {
                // Critical iOS QuickType invariant: NEVER disable autocorrection when autofill is active.
                XCTAssertEqual(resolved.autocorrect, .default, "autofill \(hint) must keep autocorrect=.default")
                #if os(macOS)
                if #available(macOS 14.0, *) {
                    XCTAssertNotNil(NveTextInputHints.macContentType(for: hint), "hint \(hint) must map to NSTextContentType")
                }
                #endif
            }
        }
    }

    func testInputModePrecedenceSecurePinAndMaxLengthGuard() {
        // Explicit inputMode overrides inputKind.
        let otp = NveTextInputProps(
            value: "", placeholder: "000000", secure: false, multiline: false,
            readOnly: false, disabled: false, inputKind: .text,
            inputMode: .numeric, autofill: .oneTimeCode, maxLength: 6
        )
        let otpHints = NveTextInputHints.resolve(otp)
        XCTAssertEqual(otpHints.keyboard, .numberPad)
        XCTAssertEqual(otpHints.returnKey, .done)
        XCTAssertEqual(otpHints.autocap, .none)
        XCTAssertEqual(otpHints.autocorrect, .default)

        // Secure numeric PIN keeps numeric keypad.
        let pin = NveTextInputProps(
            value: "", placeholder: "", secure: true, multiline: false,
            readOnly: false, disabled: false, inputKind: .text,
            inputMode: .numeric, autofill: .off, maxLength: 4
        )
        let pinHints = NveTextInputHints.resolve(pin)
        XCTAssertEqual(pinHints.keyboard, .numberPad)
        XCTAssertEqual(pinHints.autocorrect, .no)

        // Search input sets search return key unless multiline.
        let search = NveTextInputProps(
            value: "", placeholder: "", secure: false, multiline: false,
            readOnly: false, disabled: false, inputKind: .search,
            inputMode: .text, autofill: .off, maxLength: 0
        )
        XCTAssertEqual(NveTextInputHints.resolve(search).keyboard, .webSearch)
        XCTAssertEqual(NveTextInputHints.resolve(search).returnKey, .search)

        let multi = NveTextInputProps(
            value: "", placeholder: "", secure: false, multiline: true,
            readOnly: false, disabled: false, inputKind: .search,
            inputMode: .search, autofill: .off, maxLength: 0
        )
        XCTAssertEqual(NveTextInputHints.resolve(multi).returnKey, .default)

        // Grapheme-safe maxLength guard (allows backspace & active IME marked text).
        XCTAssertTrue(NveTextInputHints.shouldAllowReplacement(
            current: "12345", range: NSRange(location: 5, length: 0), replacement: "6", maxLength: 6, hasMarkedText: false
        ))
        XCTAssertFalse(NveTextInputHints.shouldAllowReplacement(
            current: "123456", range: NSRange(location: 6, length: 0), replacement: "7", maxLength: 6, hasMarkedText: false
        ))
        XCTAssertTrue(NveTextInputHints.shouldAllowReplacement(
            current: "123456", range: NSRange(location: 5, length: 1), replacement: "", maxLength: 6, hasMarkedText: false
        ))
        XCTAssertTrue(NveTextInputHints.shouldAllowReplacement(
            current: "123456", range: NSRange(location: 6, length: 0), replacement: "あ", maxLength: 6, hasMarkedText: true
        ))
        // Multi-scalar ZWJ emoji counts as 1 grapheme cluster.
        let zwj = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}"
        XCTAssertTrue(NveTextInputHints.shouldAllowReplacement(
            current: "ab", range: NSRange(location: 2, length: 0), replacement: zwj, maxLength: 3, hasMarkedText: false
        ))
        XCTAssertFalse(NveTextInputHints.shouldAllowReplacement(
            current: "abc", range: NSRange(location: 3, length: 0), replacement: zwj, maxLength: 3, hasMarkedText: false
        ))
    }

    func testKeyboardGeometryDockedSplitScreenFloatingAndWireEncoding() throws {
        // 1. Full-screen docked iPhone keyboard.
        let full = NveWindowInsetsGeometry.computeKeyboard(
            viewBounds: CGRect(x: 0, y: 0, width: 390, height: 844),
            keyboardFrameInView: CGRect(x: 0, y: 508, width: 390, height: 336),
            isHide: false,
            animationDurationSeconds: 0.25
        )
        XCTAssertEqual(full.height, 336, accuracy: 0.01)
        XCTAssertEqual(full.animationDurationMs, 250)
        XCTAssertEqual(full.flags, UInt16(nveKeyboardInsetFlagVisible | nveKeyboardInsetFlagInteractiveDismiss))

        let kbBytes = NveWindowInsetsGeometry.encodeKeyboardLE(full)
        XCTAssertEqual(kbBytes.count, Int(nveWindowKeyboardInsetsBytes))
        let decodedH = kbBytes.withUnsafeBytes { Float(bitPattern: $0.load(fromByteOffset: 0, as: UInt32.self).littleEndian) }
        let decodedDur = kbBytes.withUnsafeBytes { $0.load(fromByteOffset: 4, as: UInt16.self).littleEndian }
        let decodedFlags = kbBytes.withUnsafeBytes { $0.load(fromByteOffset: 6, as: UInt16.self).littleEndian }
        XCTAssertEqual(decodedH, 336, accuracy: 0.01)
        XCTAssertEqual(decodedDur, 250)
        XCTAssertEqual(decodedFlags, full.flags)

        // 2. iPad Split View docked keyboard.
        let split = NveWindowInsetsGeometry.computeKeyboard(
            viewBounds: CGRect(x: 0, y: 0, width: 375, height: 1024),
            keyboardFrameInView: CGRect(x: -649, y: 680, width: 1024, height: 344),
            isHide: false,
            animationDurationSeconds: 0.25
        )
        XCTAssertEqual(split.height, 344, accuracy: 0.01)
        XCTAssertNotEqual(split.flags & UInt16(nveKeyboardInsetFlagVisible), 0)

        // 3. Floating iPad keyboard (lifted off bottom and/or narrow on wide screen) -> 0.
        let floating = NveWindowInsetsGeometry.computeKeyboard(
            viewBounds: CGRect(x: 0, y: 0, width: 1024, height: 768),
            keyboardFrameInView: CGRect(x: 600, y: 320, width: 320, height: 260),
            isHide: false,
            animationDurationSeconds: 0.25
        )
        XCTAssertEqual(floating.height, 0)
        XCTAssertEqual(floating.flags & UInt16(nveKeyboardInsetFlagVisible), 0)

        let floatingBottom = NveWindowInsetsGeometry.computeKeyboard(
            viewBounds: CGRect(x: 0, y: 0, width: 1024, height: 768),
            keyboardFrameInView: CGRect(x: 680, y: 508, width: 320, height: 260),
            isHide: false,
            animationDurationSeconds: 0.25
        )
        XCTAssertEqual(floatingBottom.height, 0)
        XCTAssertEqual(floatingBottom.flags & UInt16(nveKeyboardInsetFlagVisible), 0)

        // 4. Hide notification -> 0.
        let hidden = NveWindowInsetsGeometry.computeKeyboard(
            viewBounds: CGRect(x: 0, y: 0, width: 390, height: 844),
            keyboardFrameInView: CGRect(x: 0, y: 508, width: 390, height: 336),
            isHide: true,
            animationDurationSeconds: 0.25
        )
        XCTAssertEqual(hidden.height, 0)
        XCTAssertEqual(hidden.flags & UInt16(nveKeyboardInsetFlagVisible), 0)

        // 5. Controller pushes SERVICE_WINDOW payloads directly into runtime with zero frame churn.
        let controller = try NveSurfaceController(surfaceId: 11, getInterface: noApp, runtimeApi: MockRuntime.api)
        controller.pushHostEvent(serviceId: nveServiceWindow, eventId: nveEventWindowKeyboardInsets, payload: kbBytes)
        let saBytes = NveWindowInsetsGeometry.encodeSafeAreaLE(top: 59, right: 0, bottom: 34, left: 0)
        XCTAssertEqual(saBytes.count, Int(nveWindowSafeAreaInsetsBytes))
        controller.pushHostEvent(serviceId: nveServiceWindow, eventId: nveEventWindowSafeAreaInsets, payload: saBytes)
        XCTAssertEqual(m.pushedEvents.count, 2)
        XCTAssertEqual(m.pushedEvents[0].0, nveServiceWindow)
        XCTAssertEqual(m.pushedEvents[0].1, nveEventWindowKeyboardInsets)
        XCTAssertEqual(m.pushedEvents[0].2, Array(kbBytes))
        XCTAssertEqual(m.pushedEvents[1].0, nveServiceWindow)
        XCTAssertEqual(m.pushedEvents[1].1, nveEventWindowSafeAreaInsets)
        XCTAssertEqual(m.pushedEvents[1].2, Array(saBytes))
    }

    func testSceneDecodesInputModeAutofillAndSelectableTextOverlays() throws {
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 400, height: 400))
        let inputNode = s.node(parent: root, rect: CGRect(x: 10, y: 10, width: 200, height: 40))
        let selTextNode = s.node(parent: root, rect: CGRect(x: 10, y: 60, width: 200, height: 30))
        let plainTextNode = s.node(parent: root, rect: CGRect(x: 10, y: 100, width: 200, height: 30))
        s.setChildren(root, [inputNode, selTextNode, plainTextNode])

        let (valOff, valLen) = s.str("")
        let (phOff, phLen) = s.str("6-digit code")
        s.edit(NveTables.TextInput.key, words: NveTables.TextInput.words, sparse: true, defaults: NveTables.TextInput.defaults, inputNode) {
            SceneBuilder.put(&$0, NveTables.TextInput.value, valOff)
            $0[Int(NveTables.TextInput.value.word) + 1] = valLen
            SceneBuilder.put(&$0, NveTables.TextInput.placeholder, phOff)
            $0[Int(NveTables.TextInput.placeholder.word) + 1] = phLen
            SceneBuilder.put(&$0, NveTables.TextInput.inputMode, NveInputMode.numeric.rawValue)
            SceneBuilder.put(&$0, NveTables.TextInput.autofill, NveAutofillHint.oneTimeCode.rawValue)
            SceneBuilder.put(&$0, NveTables.TextInput.maxLength, UInt32(6))
        }

        let (selOff, selLen) = s.str("Copy this invoice code")
        s.edit(NveTables.Text.key, words: NveTables.Text.words, sparse: true, defaults: NveTables.Text.defaults, selTextNode) {
            SceneBuilder.put(&$0, NveTables.Text.text, selOff)
            $0[Int(NveTables.Text.text.word) + 1] = selLen
        }
        s.edit(NveTables.Typography.key, words: NveTables.Typography.words, sparse: true, defaults: NveTables.Typography.defaults, selTextNode) {
            $0[0] |= NveTables.Typography.userSelect.explicitMask
            SceneBuilder.put(&$0, NveTables.Typography.userSelect, NveUserSelect.text.rawValue)
        }

        let (plainOff, plainLen) = s.str("Non-selectable label")
        s.edit(NveTables.Text.key, words: NveTables.Text.words, sparse: true, defaults: NveTables.Text.defaults, plainTextNode) {
            SceneBuilder.put(&$0, NveTables.Text.text, plainOff)
            $0[Int(NveTables.Text.text.word) + 1] = plainLen
        }

        m.scene = s
        let controller = try NveSurfaceController(surfaceId: 12, getInterface: noApp, runtimeApi: MockRuntime.api)
        controller.store.sync()

        let overlays = controller.store.sceneOverlays(includeTextInputs: true, includeSelectableText: true)
        XCTAssertEqual(overlays.inputs.count, 1)
        XCTAssertEqual(overlays.inputs[0].props.inputMode, .numeric)
        XCTAssertEqual(overlays.inputs[0].props.autofill, .oneTimeCode)
        XCTAssertEqual(overlays.inputs[0].props.maxLength, 6)

        XCTAssertEqual(overlays.selectableTexts.count, 1, "only user-select: text|all mounts a selectable overlay")
        XCTAssertEqual(overlays.selectableTexts[0].id, selTextNode)
        XCTAssertEqual(overlays.selectableTexts[0].text, "Copy this invoice code")
        XCTAssertEqual(overlays.selectableTexts[0].style.userSelect, .text)
    }
}
