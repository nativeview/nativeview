import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewSwiftUI
import NativeViewSwiftUITestSupport
import NativeViewTextInputApple
import SwiftUI
import XCTest
@testable import NativeViewTextInputSwiftUI

#if os(macOS)
import AppKit
#endif

private func textEventIds(_ batch: [NativeViewSwiftUI.NvEvent]) -> [(kind: NativeViewSwiftUI.NvEventKind, eventId: UInt32?, text: String?)] {
    batch.map { ev in
        if case let .tableText(table, eventId, text) = ev.payload {
            XCTAssertEqual(table, NvTextInputTables.TextInput.key)
            return (ev.kind, eventId, text)
        }
        return (ev.kind, nil, nil)
    }
}

final class NativeViewTextInputSwiftUITests: XCTestCase {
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
                #if os(macOS)
                XCTAssertNil(NvTextInputHints.macContentType(for: hint))
                #endif
            } else {
                XCTAssertEqual(resolved.autocorrect, .default, "autofill \(hint) must keep autocorrect=.default")
                XCTAssertFalse(resolved.suppressInlinePrediction)
                #if os(macOS)
                if #available(macOS 14.0, *) {
                    XCTAssertNotNil(NvTextInputHints.macContentType(for: hint))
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
            NvTextInputTables.TextInput.key, words: NvTextInputTables.TextInput.words,
            sparse: true, defaults: NvTextInputTables.TextInput.defaults, input, primary: true
        ) {
            NvSwiftUISceneDouble.putStr(&$0, NvTextInputTables.TextInput.value, initialVal)
            NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.multiline, UInt32(1))
            NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.maxLength, UInt32(4))
        }
        d.focusable = [input.raw]
        let registry = NvSwiftUIComponentRegistry(overlays: [NvTextInputOverlayComponent()])
        let controller = try d.makeController(surfaceId: 71, components: registry)
        controller.store.sync()

        let desc = try XCTUnwrap(controller.store.textInputs().first)
        let coord = NvMacTextInputRepresentable.Coordinator(descriptor: desc, controller: controller)
        let tv = NvPlatformNSTextView(frame: NSRect(x: 0, y: 0, width: 180, height: 50))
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
                NvTextInputTables.TextInput.key, words: NvTextInputTables.TextInput.words,
                sparse: true, defaults: NvTextInputTables.TextInput.defaults, input, primary: true
            ) {
                NvSwiftUISceneDouble.putStr(&$0, NvTextInputTables.TextInput.value, v)
                NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.multiline, UInt32(1))
                NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.maxLength, UInt32(4))
            }
            d.frameId += 1
        }
        d.onDispatchEvents = { batch in
            for ev in batch {
                if case let .tableText(tbl, eventId, val) = ev.payload,
                   tbl == NvTextInputTables.TextInput.key,
                   eventId == NvTextInputTables.TextInput.Event.change.rawValue
                {
                    publishInput(val)
                }
            }
        }

        d.dispatchedBatches.removeAll()
        tv.setMarkedText("ni", selectedRange: NSRange(location: 2, length: 0), replacementRange: NSRange(location: NSNotFound, length: 0))
        let compStarts = d.dispatchedBatches.flatMap { $0 }.filter { $0.kind != .focus }
        XCTAssertEqual(textEventIds(compStarts).map(\.eventId), [NvTextInputTables.TextInput.Event.compositionStart.rawValue])

        d.dispatchedBatches.removeAll()
        tv.insertText("你", replacementRange: NSRange(location: NSNotFound, length: 0))
        let commitBatches = d.dispatchedBatches.filter { $0.contains { $0.kind != .focus && $0.kind != .blur } }
        XCTAssertEqual(commitBatches.count, 1)
        let commitDecoded = textEventIds(commitBatches[0])
        XCTAssertEqual(commitDecoded.map(\.eventId), [
            NvTextInputTables.TextInput.Event.compositionEnd.rawValue,
            NvTextInputTables.TextInput.Event.change.rawValue,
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
            NvTextInputTables.TextInput.Event.compositionEnd.rawValue,
            NvTextInputTables.TextInput.Event.change.rawValue,
        ])
        XCTAssertEqual(tv.string, "SNAP")

        // Dismantle / teardown clears delegates synchronously and defers focus/IME events off view update.
        _ = coord.state.handleFocusChange(true)
        _ = coord.state.handleUserEdit(newText: "SNAPz", hasMarkedText: true, markedText: "z")
        d.dispatchedBatches.removeAll()
        let host = NvMacClippedOverlayHostView(contentView: tv)
        NvMacTextInputRepresentable.dismantleNSView(host, coordinator: coord)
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
        let defaultStyle = NvTextStyle(
            color: nil, fontSize: 14, fontWeight: 400, italic: false, align: .start, maxLines: 1, decoration: 0
        )
        let singleDesc = NvTextInputDescriptor(
            id: input, frame: CGRect(x: 0, y: 0, width: 100, height: 24), visibleClip: nil,
            props: NvTextInputProps(value: "hello", placeholder: "", secure: false, multiline: false, readOnly: false, disabled: false, inputKind: .text),
            style: defaultStyle, opacity: 1, accessibilityLabel: "Input", accessibilityHint: nil
        )
        let singleCoord = NvMacTextInputRepresentable.Coordinator(descriptor: singleDesc, controller: controller)
        singleCoord.textField = singleField
        _ = singleCoord.state.shouldApplyAppValue("hello", currentShownText: "hello", hasMarkedText: false)
        _ = singleCoord.state.handleUserEdit(newText: "helloz", hasMarkedText: true, markedText: "z")
        d.dispatchedBatches.removeAll()
        let dummyEditor = NSTextView(frame: .zero)
        dummyEditor.string = "hello"
        XCTAssertTrue(singleCoord.control(singleField, textView: dummyEditor, doCommandBy: #selector(NSResponder.insertNewline(_:))))
        XCTAssertFalse(singleCoord.state.isComposing)
        XCTAssertEqual(textEventIds(d.dispatchedBatches.last ?? []).map(\.eventId), [
            NvTextInputTables.TextInput.Event.compositionEnd.rawValue,
            NvTextInputTables.TextInput.Event.submit.rawValue,
        ])

        singleCoord.descriptor = NvTextInputDescriptor(
            id: input, frame: CGRect(x: 0, y: 0, width: 100, height: 24), visibleClip: nil,
            props: NvTextInputProps(value: "hello", placeholder: "", secure: false, multiline: false, readOnly: true, disabled: false, inputKind: .text),
            style: defaultStyle, opacity: 1, accessibilityLabel: "Input", accessibilityHint: nil
        )
        d.dispatchedBatches.removeAll()
        XCTAssertFalse(singleCoord.control(singleField, textView: dummyEditor, doCommandBy: #selector(NSResponder.insertNewline(_:))))
        XCTAssertTrue(d.dispatchedBatches.isEmpty)

        // Clipped host rejects hits outside scroll clip bounds.
        let parent = NSView(frame: NSRect(x: 0, y: 0, width: 200, height: 100))
        let inner = NSView(frame: .zero)
        let clippedHost = NvMacClippedOverlayHostView(contentView: inner)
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
            NvTextInputTables.TextInput.key, words: NvTextInputTables.TextInput.words,
            sparse: true, defaults: NvTextInputTables.TextInput.defaults, plain, primary: true
        ) {
            NvSwiftUISceneDouble.putStr(&$0, NvTextInputTables.TextInput.value, plainVal)
            NvSwiftUISceneDouble.putStr(&$0, NvTextInputTables.TextInput.placeholder, plainPh)
            NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.valueGen, UInt32(1))
        }

        let pwdVal = d.intern("s3cr3t")
        let pwdPh = d.intern("Password")
        d.edit(
            NvTextInputTables.TextInput.key, words: NvTextInputTables.TextInput.words,
            sparse: true, defaults: NvTextInputTables.TextInput.defaults, pwdMulti, primary: true
        ) {
            NvSwiftUISceneDouble.putStr(&$0, NvTextInputTables.TextInput.value, pwdVal)
            NvSwiftUISceneDouble.putStr(&$0, NvTextInputTables.TextInput.placeholder, pwdPh)
            NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.inputKind, NativeViewTextInputApple.NvInputKind.password.rawValue)
            NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.multiline, UInt32(1))
        }

        let comp = NvTextInputOverlayComponent()
        let registry = NvSwiftUIComponentRegistry(overlays: [comp])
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

        // 2. Exercise `NvTextInputOverlayComponent.makeView` + `NvMacTextInputRepresentable.makeNSView`/`updateNSView`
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

        // 3. Finding #4: `nv.text_input.value_gen` app-reset round-trip through live `updateNSView`.
        let coord = try XCTUnwrap(plainField.delegate as? NvMacTextInputRepresentable.Coordinator)
        // Simulate async/non-echoing user edit "abcd" while app keeps "abc" at gen 1.
        _ = coord.state.handleUserEdit(newText: "abcd", hasMarkedText: false, markedText: nil)
        plainField.stringValue = "abcd"
        // Same value="abc", same valueGen=1 -> updateNSView must NOT clobber "abcd".
        hostPlain.rootView = comp.makeView(descriptor: overlays[0], controller: controller)
        hostPlain.layoutSubtreeIfNeeded()
        XCTAssertEqual(plainField.stringValue, "abcd")

        // Bump `nv.text_input.value_gen` -> 2 with same value="abc" -> updateNSView MUST snap back to "abc".
        d.edit(
            NvTextInputTables.TextInput.key, words: NvTextInputTables.TextInput.words,
            sparse: true, defaults: NvTextInputTables.TextInput.defaults, plain, primary: true
        ) {
            NvSwiftUISceneDouble.putStr(&$0, NvTextInputTables.TextInput.value, plainVal)
            NvSwiftUISceneDouble.putStr(&$0, NvTextInputTables.TextInput.placeholder, plainPh)
            NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.valueGen, UInt32(2))
        }
        d.frameId += 1
        controller.store.sync()
        XCTAssertEqual(controller.store.textInputValueGen(for: plain), 2)
        let overlaysGen2 = controller.store.sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays
        hostPlain.rootView = comp.makeView(descriptor: overlaysGen2[0], controller: controller)
        hostPlain.layoutSubtreeIfNeeded()
        XCTAssertEqual(plainField.stringValue, "abc")

        // 4. R6: Explicit bumped `value_gen` reset to an intermediate local edit (`abc@2 -> B -> C -> B@3`)
        //    must reset the live `NSTextField` to "B" rather than absorbing "B" as a lagging echo.
        _ = coord.state.handleUserEdit(newText: "B", hasMarkedText: false, markedText: nil)
        _ = coord.state.handleUserEdit(newText: "C", hasMarkedText: false, markedText: nil)
        plainField.stringValue = "C"
        let bVal = d.intern("B")
        d.edit(
            NvTextInputTables.TextInput.key, words: NvTextInputTables.TextInput.words,
            sparse: true, defaults: NvTextInputTables.TextInput.defaults, plain, primary: true
        ) {
            NvSwiftUISceneDouble.putStr(&$0, NvTextInputTables.TextInput.value, bVal)
            NvSwiftUISceneDouble.putStr(&$0, NvTextInputTables.TextInput.placeholder, plainPh)
            NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.valueGen, UInt32(3))
        }
        d.frameId += 1
        controller.store.sync()
        let overlaysGen3 = controller.store.sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays
        hostPlain.rootView = comp.makeView(descriptor: overlaysGen3[0], controller: controller)
        hostPlain.layoutSubtreeIfNeeded()
        XCTAssertEqual(plainField.stringValue, "B")

        // 4. Finding #7: re-entrant `NvSurfaceController.dispatchBatch` does not clobber outer batch.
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
