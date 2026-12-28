import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewWatchOS
import NativeViewWatchOSTestSupport
import NativeViewTextInputApple
import SwiftUI
import XCTest
@testable import NativeViewTextInputWatchOS

final class NativeViewTextInputWatchOSTests: XCTestCase {
    private var d: NvSwiftUISceneDouble { NvSwiftUISceneDouble.shared }

    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    @MainActor
    func testOverlayDescriptorPassiveFallbackSkipAndAccessibility() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 220, height: 110))
        let input = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 180, height: 40))
        let secret = d.addNode(parent: root, rect: CGRect(x: 10, y: 60, width: 180, height: 40))
        d.setChildren(root, [input, secret])
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, root) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(255, 255, 255))
        }
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, input) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(255, 255, 255))
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderWidth, Float(2).bitPattern)
        }
        d.edit(NvTables.Layout.key, words: NvTables.Layout.words, sparse: false, defaults: NvTables.Layout.defaults, input) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Layout.paddingLeft, Float(8).bitPattern & ~3)
            NvSwiftUISceneDouble.put(&$0, NvTables.Layout.paddingTop, Float(6).bitPattern & ~3)
            NvSwiftUISceneDouble.put(&$0, NvTables.Layout.paddingRight, Float(10).bitPattern & ~3)
            NvSwiftUISceneDouble.put(&$0, NvTables.Layout.paddingBottom, Float(4).bitPattern & ~3)
        }
        let val = d.intern("VISIBLE_TEXT")
        let ph = d.intern("Enter...")
        d.edit(
            NvTextInputTables.TextInput.key, words: NvTextInputTables.TextInput.words,
            sparse: true, defaults: NvTextInputTables.TextInput.defaults, input, primary: true
        ) {
            NvSwiftUISceneDouble.putStr(&$0, NvTextInputTables.TextInput.value, val)
            NvSwiftUISceneDouble.putStr(&$0, NvTextInputTables.TextInput.placeholder, ph)
            NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.readOnly, UInt32(1))
            NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.inputKind, NativeViewTextInputApple.NvInputKind.email.rawValue)
            NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.inputMode, NativeViewTextInputApple.NvInputMode.numeric.rawValue)
            NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.autofill, NativeViewTextInputApple.NvAutofillHint.oneTimeCode.rawValue)
            NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.maxLength, UInt32(6))
        }
        let secVal = d.intern("hunter2")
        let secPh = d.intern("Password")
        d.edit(
            NvTextInputTables.TextInput.key, words: NvTextInputTables.TextInput.words,
            sparse: true, defaults: NvTextInputTables.TextInput.defaults, secret, primary: true
        ) {
            NvSwiftUISceneDouble.putStr(&$0, NvTextInputTables.TextInput.value, secVal)
            NvSwiftUISceneDouble.putStr(&$0, NvTextInputTables.TextInput.placeholder, secPh)
            NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.secure, UInt32(1))
        }

        let registry = NvSwiftUIComponentRegistry(overlays: [NvTextInputOverlayComponent()])
        let controller = try d.makeController(surfaceId: 70, components: registry)
        controller.store.sync()

        let inputs = controller.store.textInputs()
        XCTAssertEqual(inputs.count, 2)
        XCTAssertEqual(inputs[0].id, input)
        // Content-box subtracts border (2) + layout padding (L:8, T:6, R:10, B:4).
        XCTAssertEqual(inputs[0].frame, CGRect(x: 20, y: 18, width: 158, height: 26))
        XCTAssertEqual(inputs[0].props.value, "VISIBLE_TEXT")
        XCTAssertEqual(inputs[0].props.placeholder, "Enter...")
        XCTAssertTrue(inputs[0].props.readOnly)
        XCTAssertEqual(inputs[0].props.inputKind, .email)
        XCTAssertEqual(inputs[0].props.inputMode, .numeric)
        XCTAssertEqual(inputs[0].props.autofill, .oneTimeCode)
        XCTAssertEqual(inputs[0].props.maxLength, 6)

        let a11yById = Dictionary(uniqueKeysWithValues: controller.store.accessibilityElements().map { ($0.id, $0) })
        XCTAssertEqual(a11yById[input]?.role, .textField)
        XCTAssertEqual(a11yById[input]?.label, "Enter...")
        XCTAssertEqual(a11yById[input]?.value, "VISIBLE_TEXT")
        XCTAssertEqual(a11yById[secret]?.role, .textField)
        XCTAssertEqual(a11yById[secret]?.label, "Password")
        XCTAssertEqual(a11yById[secret]?.value, "•••••••")
        XCTAssertTrue(a11yById[secret]?.isSecure == true)

        func countDarkPixels(skip: Set<NodeId>) throws -> Int {
            let canvas = Canvas { ctx, _ in
                NvSceneRenderer.draw(store: controller.store, into: &ctx, skipOverlayIds: skip)
            }.frame(width: 220, height: 110)
            let r = ImageRenderer(content: canvas)
            r.scale = 1
            let cg = try XCTUnwrap(r.cgImage)
            return nvCountPixels(cg, in: CGRect(x: 12, y: 12, width: 176, height: 36)) { red, green, blue, _ in
                red < 150 && green < 150 && blue < 150
            }
        }
        XCTAssertGreaterThan(try countDarkPixels(skip: []), 20, "passive paintFallback draws when not mounted")
        XCTAssertEqual(try countDarkPixels(skip: [input]), 0, "mounted overlay skips passive fallback paint")
    }

    func testAll16AutofillHintsAndQuickTypeAutocorrectRule() {
        let absent = NvTextInputProps(
            value: "", placeholder: "", secure: false, multiline: false,
            readOnly: false, disabled: false, inputKind: .text
        )
        let absentResolved = NvTextInputHints.resolve(absent.hintInput)
        XCTAssertNil(absentResolved.autofill)
        XCTAssertEqual(absentResolved.autocorrect, .default)
        XCTAssertFalse(absentResolved.suppressInlinePrediction)

        for hint in NativeViewTextInputApple.NvAutofillHint.allCases {
            let props = NvTextInputProps(
                value: "", placeholder: "", secure: false, multiline: false,
                readOnly: false, disabled: false, inputKind: .text, autofill: hint
            )
            let resolved = NvTextInputHints.resolve(props.hintInput)
            XCTAssertEqual(resolved.autofill, hint)
            if hint == .off {
                XCTAssertEqual(resolved.autocorrect, .no)
                XCTAssertTrue(resolved.suppressInlinePrediction)
            } else {
                XCTAssertEqual(resolved.autocorrect, .default, "autofill \(hint) must keep autocorrect=.default")
                XCTAssertFalse(resolved.suppressInlinePrediction)
            }
        }
    }

    @MainActor
    func testKeyDownPreventDefaultSubmitAndImeComposing() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 220, height: 100))
        let input = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 180, height: 40))
        d.setChildren(root, [input])
        let registry = NvSwiftUIComponentRegistry(overlays: [NvTextInputOverlayComponent()])
        let controller = try d.makeController(surfaceId: 71, components: registry)
        controller.store.sync()

        // 1. Prevented Enter suppresses NV_TEXT_INPUT_EVENT_SUBMIT and dispatches KeyDown with IN_TEXT_INPUT.
        d.nextDispatchDisposition = UInt32(NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT)
        XCTAssertTrue(
            NvWatchTextInputKeyHandler.handleSubmit(controller: controller, nodeId: input, value: "draft", disabled: false)
        )
        XCTAssertEqual(d.dispatchedBatches.count, 1)
        let enterEv = try XCTUnwrap(d.dispatchedBatches.first?.first)
        XCTAssertEqual(enterEv.record.interaction, .keyDown)
        XCTAssertEqual(enterEv.key, "Enter")
        XCTAssertTrue(enterEv.record.flags.contains(.inTextInput))

        // 2. Prevented Tab, Shift+Tab, and Cmd+Z return true (suppress OS default); KeyUp never swallows.
        XCTAssertTrue(NvWatchTextInputKeyHandler.handleKey(controller: controller, nodeId: input, down: true, key: "Tab", code: "Tab"))
        XCTAssertTrue(NvWatchTextInputKeyHandler.handleKey(controller: controller, nodeId: input, down: true, key: "Tab", code: "Tab", flags: .modShift))
        XCTAssertTrue(NvWatchTextInputKeyHandler.handleKey(controller: controller, nodeId: input, down: true, key: "z", code: "KeyZ", flags: .modMeta))
        XCTAssertFalse(NvWatchTextInputKeyHandler.handleKey(controller: controller, nodeId: input, down: false, key: "z", code: "KeyZ", flags: .modMeta))

        // 3. Active IME composing NEVER swallows even when runtime returns CONSUMED_PREVENT_DEFAULT.
        XCTAssertFalse(
            NvWatchTextInputKeyHandler.handleKey(
                controller: controller, nodeId: input, down: true, key: "Enter", code: "Enter", composing: true
            )
        )
        let compEv = try XCTUnwrap(d.dispatchedBatches.last?.first)
        XCTAssertTrue(compEv.record.flags.contains(.composing))
        XCTAssertTrue(compEv.record.flags.contains(.inTextInput))

        // 4. Unprevented Enter emits KeyDown followed by NV_TEXT_INPUT_EVENT_SUBMIT.
        d.nextDispatchDisposition = UInt32(NV_INPUT_DISPOSITION_PASS_THROUGH)
        d.dispatchedBatches.removeAll()
        XCTAssertFalse(
            NvWatchTextInputKeyHandler.handleSubmit(controller: controller, nodeId: input, value: "hello", disabled: false)
        )
        XCTAssertEqual(d.dispatchedBatches.count, 2)
        XCTAssertEqual(d.dispatchedBatches[0].first?.record.interaction, .keyDown)
        XCTAssertEqual(d.dispatchedBatches[1].first?.record.table, NvTextInputTables.TextInput.key)
        XCTAssertEqual(d.dispatchedBatches[1].first?.record.event, NvTextInputTables.TextInput.Event.submit.rawValue)
        XCTAssertEqual(d.dispatchedBatches[1].first?.text, "hello")

        // 5. Hardware Return (.onKeyPress -> .onSubmit) dispatches KeyDown("Enter") ONCE + 1 Submit,
        //    and W3C code maps printable characters properly ("z" -> "KeyZ", "5" -> "Digit5", " " -> "Space").
        XCTAssertEqual(NvWatchTextInputKeyHandler.w3cCode(forKey: "z"), "KeyZ")
        XCTAssertEqual(NvWatchTextInputKeyHandler.w3cCode(forKey: "5"), "Digit5")
        XCTAssertEqual(NvWatchTextInputKeyHandler.w3cCode(forKey: " "), "Space")
        XCTAssertEqual(NvWatchTextInputKeyHandler.w3cCode(forKey: "Enter"), "Enter")
        XCTAssertEqual(NvWatchTextInputKeyHandler.w3cCode(forKey: "e\u{0301}"), "e\u{0301}")
        d.dispatchedBatches.removeAll()
        XCTAssertFalse(
            NvWatchTextInputKeyHandler.handleKey(controller: controller, nodeId: input, down: true, key: "Enter")
        )
        XCTAssertFalse(
            NvWatchTextInputKeyHandler.handleSubmit(
                controller: controller, nodeId: input, value: "once", disabled: false, alreadyDispatchedKeyDown: true
            )
        )
        XCTAssertEqual(d.dispatchedBatches.count, 2)
        XCTAssertEqual(d.dispatchedBatches[0].first?.record.interaction, .keyDown)
        XCTAssertEqual(d.dispatchedBatches[0].first?.key, "Enter")
        XCTAssertEqual(d.dispatchedBatches[1].first?.record.event, NvTextInputTables.TextInput.Event.submit.rawValue)
    }
}
