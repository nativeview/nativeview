import CNveAbi
import CoreGraphics
import Foundation
import NveHost
import NveSwiftUI
import NveSwiftUITestSupport
import NveTextInputApple
import SwiftUI
import XCTest
@testable import NveTextInputSwiftUI

#if os(macOS)
import AppKit
#endif

private func textEventIds(_ batch: [NveSwiftUI.NveEvent]) -> [(kind: NveSwiftUI.NveEventKind, eventId: UInt32?, text: String?)] {
    batch.map { ev in
        if case let .tableText(table, eventId, text) = ev.payload {
            XCTAssertEqual(table, NveTextInputTables.TextInput.key)
            return (ev.kind, eventId, text)
        }
        return (ev.kind, nil, nil)
    }
}

final class NveTextInputSwiftUITests: XCTestCase {
    private var d: NveSwiftUISceneDouble { NveSwiftUISceneDouble.shared }

    override func setUp() {
        super.setUp()
        NveSwiftUISceneDouble.shared.reset()
    }

    @MainActor
    func testOverlayDescriptorPassiveFallbackSkipAndAccessibility() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 220, height: 110))
        let input = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 180, height: 40))
        let secret = d.addNode(parent: root, rect: CGRect(x: 10, y: 60, width: 180, height: 40))
        d.setChildren(root, [input, secret])
        d.edit(NveTables.Visual.key, words: NveTables.Visual.words, sparse: false, defaults: NveTables.Visual.defaults, root) {
            NveSwiftUISceneDouble.put(&$0, NveTables.Visual.background, Rgba.pack(255, 255, 255))
        }
        d.edit(NveTables.Visual.key, words: NveTables.Visual.words, sparse: false, defaults: NveTables.Visual.defaults, input) {
            NveSwiftUISceneDouble.put(&$0, NveTables.Visual.background, Rgba.pack(255, 255, 255))
            NveSwiftUISceneDouble.put(&$0, NveTables.Visual.borderWidth, Float(2).bitPattern)
        }
        d.edit(NveTables.Layout.key, words: NveTables.Layout.words, sparse: false, defaults: NveTables.Layout.defaults, input) {
            NveSwiftUISceneDouble.put(&$0, NveTables.Layout.paddingLeft, Float(8).bitPattern & ~3)
            NveSwiftUISceneDouble.put(&$0, NveTables.Layout.paddingTop, Float(6).bitPattern & ~3)
            NveSwiftUISceneDouble.put(&$0, NveTables.Layout.paddingRight, Float(10).bitPattern & ~3)
            NveSwiftUISceneDouble.put(&$0, NveTables.Layout.paddingBottom, Float(4).bitPattern & ~3)
        }
        let val = d.intern("VISIBLE_TEXT")
        let ph = d.intern("Enter...")
        d.edit(
            NveTextInputTables.TextInput.key, words: NveTextInputTables.TextInput.words,
            sparse: true, defaults: NveTextInputTables.TextInput.defaults, input, primary: true
        ) {
            NveSwiftUISceneDouble.putStr(&$0, NveTextInputTables.TextInput.value, val)
            NveSwiftUISceneDouble.putStr(&$0, NveTextInputTables.TextInput.placeholder, ph)
            NveSwiftUISceneDouble.put(&$0, NveTextInputTables.TextInput.readOnly, UInt32(1))
            NveSwiftUISceneDouble.put(&$0, NveTextInputTables.TextInput.inputKind, NveTextInputApple.NveInputKind.email.rawValue)
            NveSwiftUISceneDouble.put(&$0, NveTextInputTables.TextInput.inputMode, NveTextInputApple.NveInputMode.numeric.rawValue)
            NveSwiftUISceneDouble.put(&$0, NveTextInputTables.TextInput.autofill, NveTextInputApple.NveAutofillHint.oneTimeCode.rawValue)
            NveSwiftUISceneDouble.put(&$0, NveTextInputTables.TextInput.maxLength, UInt32(6))
        }
        let secVal = d.intern("hunter2")
        let secPh = d.intern("Password")
        d.edit(
            NveTextInputTables.TextInput.key, words: NveTextInputTables.TextInput.words,
            sparse: true, defaults: NveTextInputTables.TextInput.defaults, secret, primary: true
        ) {
            NveSwiftUISceneDouble.putStr(&$0, NveTextInputTables.TextInput.value, secVal)
            NveSwiftUISceneDouble.putStr(&$0, NveTextInputTables.TextInput.placeholder, secPh)
            NveSwiftUISceneDouble.put(&$0, NveTextInputTables.TextInput.secure, UInt32(1))
        }

        let registry = NveSwiftUIComponentRegistry(overlays: [NveTextInputOverlayComponent()])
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
                NveSceneRenderer.draw(store: controller.store, into: &ctx, skipOverlayIds: skip)
            }.frame(width: 220, height: 110)
            let r = ImageRenderer(content: canvas)
            r.scale = 1
            let cg = try XCTUnwrap(r.cgImage)
            return nveCountPixels(cg, in: CGRect(x: 12, y: 12, width: 176, height: 36)) { red, green, blue, _ in
                red < 150 && green < 150 && blue < 150
            }
        }
        XCTAssertGreaterThan(try countDarkPixels(skip: []), 20, "passive paintFallback draws when not mounted")
        XCTAssertEqual(try countDarkPixels(skip: [input]), 0, "mounted overlay skips passive fallback paint")
    }

    func testAll16AutofillHintsAndQuickTypeAutocorrectRule() {
        let absent = NveTextInputProps(
            value: "", placeholder: "", secure: false, multiline: false,
            readOnly: false, disabled: false, inputKind: .text
        )
        let absentResolved = NveTextInputHints.resolve(absent.hintInput)
        XCTAssertNil(absentResolved.autofill)
        XCTAssertEqual(absentResolved.autocorrect, .default)
        XCTAssertFalse(absentResolved.suppressInlinePrediction)

        for hint in NveTextInputApple.NveAutofillHint.allCases {
            let props = NveTextInputProps(
                value: "", placeholder: "", secure: false, multiline: false,
                readOnly: false, disabled: false, inputKind: .text, autofill: hint
            )
            let resolved = NveTextInputHints.resolve(props.hintInput)
            XCTAssertEqual(resolved.autofill, hint)
            if hint == .off {
                XCTAssertEqual(resolved.autocorrect, .no)
                XCTAssertTrue(resolved.suppressInlinePrediction)
                #if os(macOS)
                XCTAssertNil(NveTextInputHints.macContentType(for: hint))
                #endif
            } else {
                XCTAssertEqual(resolved.autocorrect, .default, "autofill \(hint) must keep autocorrect=.default")
                XCTAssertFalse(resolved.suppressInlinePrediction)
                #if os(macOS)
                if #available(macOS 14.0, *) {
                    XCTAssertNotNil(NveTextInputHints.macContentType(for: hint))
                }
                #endif
            }
        }
    }

    #if os(macOS)
    @MainActor
    func testMacPlatformTextInputImeInsertHitTestClipSelectionTeardownAndSubmit() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 240, height: 100))
        let input = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 180, height: 50))
        d.setChildren(root, [input])
        let initialVal = d.intern("ab")
        d.edit(
            NveTextInputTables.TextInput.key, words: NveTextInputTables.TextInput.words,
            sparse: true, defaults: NveTextInputTables.TextInput.defaults, input, primary: true
        ) {
            NveSwiftUISceneDouble.putStr(&$0, NveTextInputTables.TextInput.value, initialVal)
            NveSwiftUISceneDouble.put(&$0, NveTextInputTables.TextInput.multiline, UInt32(1))
            NveSwiftUISceneDouble.put(&$0, NveTextInputTables.TextInput.maxLength, UInt32(4))
        }
        d.focusable = [input.raw]
        let registry = NveSwiftUIComponentRegistry(overlays: [NveTextInputOverlayComponent()])
        let controller = try d.makeController(surfaceId: 71, components: registry)
        controller.store.sync()

        let desc = try XCTUnwrap(controller.store.textInputs().first)
        let coord = NveMacTextInputRepresentable.Coordinator(descriptor: desc, controller: controller)
        let tv = NvePlatformNSTextView(frame: NSRect(x: 0, y: 0, width: 180, height: 50))
        let win = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 200, height: 80),
            styleMask: [.borderless], backing: .buffered, defer: false
        )
        win.contentView = tv
        tv.string = "ab"
        tv.setSelectedRange(NSRange(location: 2, length: 0))
        tv.delegate = coord
        tv.onMarkedTextChanged = { [weak coord, weak tv] in
            guard let coord, let tv else { return }
            coord.handleTextViewEdit(tv)
        }
        coord.textView = tv
        _ = win.makeFirstResponder(tv)
        _ = coord.state.shouldApplyAppValue("ab", currentShownText: "ab", hasMarkedText: false)

        func publishInput(_ value: String) {
            let v = d.intern(value)
            d.edit(
                NveTextInputTables.TextInput.key, words: NveTextInputTables.TextInput.words,
                sparse: true, defaults: NveTextInputTables.TextInput.defaults, input, primary: true
            ) {
                NveSwiftUISceneDouble.putStr(&$0, NveTextInputTables.TextInput.value, v)
                NveSwiftUISceneDouble.put(&$0, NveTextInputTables.TextInput.multiline, UInt32(1))
                NveSwiftUISceneDouble.put(&$0, NveTextInputTables.TextInput.maxLength, UInt32(4))
            }
            d.frameId += 1
        }
        d.onDispatchEvents = { batch in
            for ev in batch {
                if case let .tableText(tbl, eventId, val) = ev.payload,
                   tbl == NveTextInputTables.TextInput.key,
                   eventId == NveTextInputTables.TextInput.Event.change.rawValue
                {
                    publishInput(val)
                }
            }
        }

        d.dispatchedBatches.removeAll()
        tv.setMarkedText("ni", selectedRange: NSRange(location: 2, length: 0), replacementRange: NSRange(location: NSNotFound, length: 0))
        let compStarts = d.dispatchedBatches.flatMap { $0 }.filter { $0.kind != .focus }
        XCTAssertEqual(textEventIds(compStarts).map(\.eventId), [NveTextInputTables.TextInput.Event.compositionStart.rawValue])

        d.dispatchedBatches.removeAll()
        tv.insertText("你", replacementRange: NSRange(location: NSNotFound, length: 0))
        let commitBatches = d.dispatchedBatches.filter { $0.contains { $0.kind != .focus && $0.kind != .blur } }
        XCTAssertEqual(commitBatches.count, 1)
        let commitDecoded = textEventIds(commitBatches[0])
        XCTAssertEqual(commitDecoded.map(\.eventId), [
            NveTextInputTables.TextInput.Event.compositionEnd.rawValue,
            NveTextInputTables.TextInput.Event.change.rawValue,
        ])
        XCTAssertEqual(commitDecoded[0].text, "你")
        XCTAssertEqual(commitDecoded[1].text, "ab你")
        _ = win

        // Caret preservation on maxLength clamping & synchronous app snap-back.
        tv.string = "12345"; tv.setSelectedRange(NSRange(location: 2, length: 0))
        coord.handleTextViewEdit(tv)
        XCTAssertEqual(tv.string, "1234")
        XCTAssertEqual(tv.selectedRange(), NSRange(location: 2, length: 0))

        d.onDispatchEvents = { _ in publishInput("SNAP") }
        tv.string = "abcd"; tv.setSelectedRange(NSRange(location: 3, length: 0))
        coord.handleTextViewEdit(tv)
        XCTAssertEqual(tv.string, "SNAP")
        XCTAssertEqual(tv.selectedRange(), NSRange(location: 3, length: 0))
        d.onDispatchEvents = nil

        // Deferred silent IME snap-back: `tv.string` already holds the committed text before
        // silent composition teardown runs off-cycle; synchronous app rejection snaps back to "SNAP".
        tv.string = "Sxy"
        _ = coord.state.handleUserEdit(newText: "Sxy", hasMarkedText: true, markedText: "xy")
        d.dispatchedBatches.removeAll()
        d.onDispatchEvents = { _ in publishInput("SNAP") }
        coord.state.deferAppValue("SNAP")
        coord.scheduleSilentCompositionReconcile()
        XCTAssertTrue(d.dispatchedBatches.isEmpty)
        RunLoop.main.run(until: Date().addingTimeInterval(0.03))
        d.onDispatchEvents = nil
        let silentDecoded = textEventIds(d.dispatchedBatches.last ?? [])
        XCTAssertEqual(silentDecoded.map(\.eventId), [
            NveTextInputTables.TextInput.Event.compositionEnd.rawValue,
            NveTextInputTables.TextInput.Event.change.rawValue,
        ])
        XCTAssertEqual(tv.string, "SNAP")

        // Dismantle / teardown clears delegates synchronously and defers focus/IME events off view update.
        _ = coord.state.handleFocusChange(true)
        _ = coord.state.handleUserEdit(newText: "SNAPz", hasMarkedText: true, markedText: "z")
        d.dispatchedBatches.removeAll()
        let host = NveMacClippedOverlayHostView(contentView: tv)
        NveMacTextInputRepresentable.dismantleNSView(host, coordinator: coord)
        XCTAssertNil(tv.delegate)
        XCTAssertNil(tv.onMarkedTextChanged)
        XCTAssertTrue(d.dispatchedBatches.isEmpty)
        RunLoop.main.run(until: Date().addingTimeInterval(0.03))
        let teardownEvents = d.dispatchedBatches.last ?? []
        XCTAssertEqual(teardownEvents.map(\.kind), [.tableEvent, .blur])

        // Focus tracking through `dispatchBatch` updates `controller.focusedNodeId`.
        XCTAssertEqual(controller.focusedNodeId, 0)
        dispatchTextInputActions([.focus], nodeId: input, controller: controller)
        XCTAssertEqual(controller.focusedNodeId, input.raw)
        dispatchTextInputActions([.blur], nodeId: input, controller: controller)
        XCTAssertEqual(controller.focusedNodeId, 0)

        // NSTextField stuck-composition resolved on Return + readOnly submit guard.
        let singleField = NSTextField(frame: NSRect(x: 0, y: 0, width: 100, height: 24))
        singleField.stringValue = "hello"
        let defaultStyle = NveTextStyle(
            color: nil, fontSize: 14, fontWeight: 400, italic: false, align: .start, maxLines: 1, decoration: 0
        )
        let singleDesc = NveTextInputDescriptor(
            id: input, frame: CGRect(x: 0, y: 0, width: 100, height: 24), visibleClip: nil,
            props: NveTextInputProps(value: "hello", placeholder: "", secure: false, multiline: false, readOnly: false, disabled: false, inputKind: .text),
            style: defaultStyle, opacity: 1, accessibilityLabel: "Input", accessibilityHint: nil
        )
        let singleCoord = NveMacTextInputRepresentable.Coordinator(descriptor: singleDesc, controller: controller)
        singleCoord.textField = singleField
        _ = singleCoord.state.shouldApplyAppValue("hello", currentShownText: "hello", hasMarkedText: false)
        _ = singleCoord.state.handleUserEdit(newText: "helloz", hasMarkedText: true, markedText: "z")
        d.dispatchedBatches.removeAll()
        let dummyEditor = NSTextView(frame: .zero)
        dummyEditor.string = "hello"
        XCTAssertTrue(singleCoord.control(singleField, textView: dummyEditor, doCommandBy: #selector(NSResponder.insertNewline(_:))))
        XCTAssertFalse(singleCoord.state.isComposing)
        XCTAssertEqual(textEventIds(d.dispatchedBatches.last ?? []).map(\.eventId), [
            NveTextInputTables.TextInput.Event.compositionEnd.rawValue,
            NveTextInputTables.TextInput.Event.submit.rawValue,
        ])

        singleCoord.descriptor = NveTextInputDescriptor(
            id: input, frame: CGRect(x: 0, y: 0, width: 100, height: 24), visibleClip: nil,
            props: NveTextInputProps(value: "hello", placeholder: "", secure: false, multiline: false, readOnly: true, disabled: false, inputKind: .text),
            style: defaultStyle, opacity: 1, accessibilityLabel: "Input", accessibilityHint: nil
        )
        d.dispatchedBatches.removeAll()
        XCTAssertFalse(singleCoord.control(singleField, textView: dummyEditor, doCommandBy: #selector(NSResponder.insertNewline(_:))))
        XCTAssertTrue(d.dispatchedBatches.isEmpty)

        // Clipped host rejects hits outside scroll clip bounds.
        let parent = NSView(frame: NSRect(x: 0, y: 0, width: 200, height: 100))
        let inner = NSView(frame: .zero)
        let clippedHost = NveMacClippedOverlayHostView(contentView: inner)
        clippedHost.frame = NSRect(x: 0, y: 0, width: 50, height: 40)
        clippedHost.contentRect = CGRect(x: 0, y: 0, width: 120, height: 40)
        parent.addSubview(clippedHost)
        XCTAssertNotNil(clippedHost.hitTest(NSPoint(x: 25, y: 20)))
        XCTAssertNil(clippedHost.hitTest(NSPoint(x: 75, y: 20)))
    }

    @MainActor
    func testMakeViewRepresentableValueGenerationResetPasswordMultilineAndReentrantDispatchBatch() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 260, height: 160))
        let plain = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 200, height: 36))
        let pwdMulti = d.addNode(parent: root, rect: CGRect(x: 10, y: 60, width: 200, height: 60))
        d.setChildren(root, [plain, pwdMulti])

        let plainVal = d.intern("abc")
        let plainPh = d.intern("Name")
        d.edit(
            NveTextInputTables.TextInput.key, words: NveTextInputTables.TextInput.words,
            sparse: true, defaults: NveTextInputTables.TextInput.defaults, plain, primary: true
        ) {
            NveSwiftUISceneDouble.putStr(&$0, NveTextInputTables.TextInput.value, plainVal)
            NveSwiftUISceneDouble.putStr(&$0, NveTextInputTables.TextInput.placeholder, plainPh)
            NveSwiftUISceneDouble.put(&$0, NveTextInputTables.TextInput.valueGen, UInt32(1))
        }

        let pwdVal = d.intern("s3cr3t")
        let pwdPh = d.intern("Password")
        d.edit(
            NveTextInputTables.TextInput.key, words: NveTextInputTables.TextInput.words,
            sparse: true, defaults: NveTextInputTables.TextInput.defaults, pwdMulti, primary: true
        ) {
            NveSwiftUISceneDouble.putStr(&$0, NveTextInputTables.TextInput.value, pwdVal)
            NveSwiftUISceneDouble.putStr(&$0, NveTextInputTables.TextInput.placeholder, pwdPh)
            NveSwiftUISceneDouble.put(&$0, NveTextInputTables.TextInput.inputKind, NveTextInputApple.NveInputKind.password.rawValue)
            NveSwiftUISceneDouble.put(&$0, NveTextInputTables.TextInput.multiline, UInt32(1))
        }

        let comp = NveTextInputOverlayComponent()
        let registry = NveSwiftUIComponentRegistry(overlays: [comp])
        let controller = try d.makeController(surfaceId: 72, components: registry)
        controller.store.sync()

        // 1. Finding #5: inputKind == .password forces secure=true and effective multiline=false.
        let overlays = controller.store.sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays
        let descs = controller.store.textInputs()
        XCTAssertEqual(descs.count, 2)
        XCTAssertEqual(descs[0].props.valueGen, 1)
        XCTAssertEqual(controller.store.textInputValueGen(for: plain), 1)
        XCTAssertTrue(descs[1].props.secure)
        XCTAssertFalse(descs[1].props.multiline)
        let a11yById = Dictionary(uniqueKeysWithValues: controller.store.accessibilityElements().map { ($0.id, $0) })
        XCTAssertEqual(a11yById[pwdMulti]?.isSecure, true)
        XCTAssertEqual(a11yById[pwdMulti]?.value, "••••••")

        // 2. Exercise `NveTextInputOverlayComponent.makeView` + `NveMacTextInputRepresentable.makeNSView`/`updateNSView`
        //    through real `NSHostingView` mounting (single-line NSTextField & password NSSecureTextField).
        func firstSubview<T: NSView>(of type: T.Type, in view: NSView) -> T? {
            if let hit = view as? T { return hit }
            for sub in view.subviews {
                if let hit = firstSubview(of: type, in: sub) { return hit }
            }
            return nil
        }

        let hostPlain = NSHostingView(rootView: comp.makeView(descriptor: overlays[0], controller: controller))
        hostPlain.frame = NSRect(x: 0, y: 0, width: 200, height: 36)
        hostPlain.layoutSubtreeIfNeeded()
        let plainField = try XCTUnwrap(firstSubview(of: NSTextField.self, in: hostPlain))
        XCTAssertFalse(plainField is NSSecureTextField)
        XCTAssertEqual(plainField.stringValue, "abc")
        XCTAssertEqual(plainField.placeholderString, "Name")

        let hostPwd = NSHostingView(rootView: comp.makeView(descriptor: overlays[1], controller: controller))
        hostPwd.frame = NSRect(x: 0, y: 0, width: 200, height: 60)
        hostPwd.layoutSubtreeIfNeeded()
        let pwdField = try XCTUnwrap(firstSubview(of: NSSecureTextField.self, in: hostPwd))
        XCTAssertEqual(pwdField.stringValue, "s3cr3t")
        XCTAssertNil(firstSubview(of: NSTextView.self, in: hostPwd), "password + multiline must never mount NSTextView")

        // 3. Finding #4: `nve.text_input.value_gen` app-reset round-trip through live `updateNSView`.
        let coord = try XCTUnwrap(plainField.delegate as? NveMacTextInputRepresentable.Coordinator)
        // Simulate async/non-echoing user edit "abcd" while app keeps "abc" at gen 1.
        _ = coord.state.handleUserEdit(newText: "abcd", hasMarkedText: false, markedText: nil)
        plainField.stringValue = "abcd"
        // Same value="abc", same valueGen=1 -> updateNSView must NOT clobber "abcd".
        hostPlain.rootView = comp.makeView(descriptor: overlays[0], controller: controller)
        hostPlain.layoutSubtreeIfNeeded()
        XCTAssertEqual(plainField.stringValue, "abcd")

        // Bump `nve.text_input.value_gen` -> 2 with same value="abc" -> updateNSView MUST snap back to "abc".
        d.edit(
            NveTextInputTables.TextInput.key, words: NveTextInputTables.TextInput.words,
            sparse: true, defaults: NveTextInputTables.TextInput.defaults, plain, primary: true
        ) {
            NveSwiftUISceneDouble.putStr(&$0, NveTextInputTables.TextInput.value, plainVal)
            NveSwiftUISceneDouble.putStr(&$0, NveTextInputTables.TextInput.placeholder, plainPh)
            NveSwiftUISceneDouble.put(&$0, NveTextInputTables.TextInput.valueGen, UInt32(2))
        }
        d.frameId += 1
        controller.store.sync()
        XCTAssertEqual(controller.store.textInputValueGen(for: plain), 2)
        let overlaysGen2 = controller.store.sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays
        hostPlain.rootView = comp.makeView(descriptor: overlaysGen2[0], controller: controller)
        hostPlain.layoutSubtreeIfNeeded()
        XCTAssertEqual(plainField.stringValue, "abc")

        // 4. Finding #7: re-entrant `NveSurfaceController.dispatchBatch` does not clobber outer batch.
        d.dispatchedBatches.removeAll()
        var didReenter = false
        d.onDispatchEvents = { _ in
            guard !didReenter else { return }
            didReenter = true
            dispatchTextInputActions([.submit("inner")], nodeId: plain, controller: controller)
        }
        dispatchTextInputActions([.textChange("outer")], nodeId: plain, controller: controller)
        d.onDispatchEvents = nil
        XCTAssertEqual(d.dispatchedBatches.count, 2)
        XCTAssertEqual(textEventIds(d.dispatchedBatches[0]).first?.text, "outer")
        XCTAssertEqual(textEventIds(d.dispatchedBatches[1]).first?.text, "inner")
    }
    #endif
}
