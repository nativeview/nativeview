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

final class NativeViewTextInputSwiftUISelectionTests: XCTestCase {
    private var d: NvSwiftUISceneDouble { NvSwiftUISceneDouble.shared }

    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    @MainActor
    func testPropsDecodeSelectionFieldsAndListenerBit() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 220, height: 80))
        let input = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 180, height: 40))
        d.setChildren(root, [input])
        let val = d.intern("a🚀你b")
        d.edit(
            NvTextInputTables.TextInput.key, words: NvTextInputTables.TextInput.words,
            sparse: true, defaults: NvTextInputTables.TextInput.defaults, input, primary: true
        ) {
            $0[Int(NvTextInputTables.TextInput.eventsWord)] = NvTextInputTables.TextInput.Listeners.selectionChange
            NvSwiftUISceneDouble.putStr(&$0, NvTextInputTables.TextInput.value, val)
            NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.selectionStart, UInt32(1))
            NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.selectionEnd, UInt32(8))
            NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.selectionGen, UInt32(3))
        }

        let registry = NvSwiftUIComponentRegistry(overlays: [NvTextInputOverlayComponent()])
        let controller = try d.makeController(surfaceId: 80, components: registry)
        controller.store.sync()

        let desc = try XCTUnwrap(controller.store.textInputs().first)
        XCTAssertEqual(desc.props.selectionStart, 1)
        XCTAssertEqual(desc.props.selectionEnd, 8)
        XCTAssertEqual(desc.props.selectionGen, 3)
        XCTAssertTrue(desc.props.listensSelectionChange)

        let liveSel = try XCTUnwrap(controller.store.textInputSelection(for: input))
        XCTAssertEqual(liveSel.selection, NvTextSelection(anchor: 1, focus: 8))
        XCTAssertEqual(liveSel.selectionGen, 3)
    }

    #if os(macOS)
    @MainActor
    func testMacMultilineAndSingleLineSelectionSyncEchoSuppressionAndChangePayload() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 260, height: 140))
        let multi = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 200, height: 50))
        let single = d.addNode(parent: root, rect: CGRect(x: 10, y: 70, width: 200, height: 36))
        d.setChildren(root, [multi, single])

        func publish(
            _ node: NodeId,
            value: String,
            multiline: Bool,
            valueGen: UInt32 = 0,
            selStart: UInt32 = 0,
            selEnd: UInt32 = 0,
            selGen: UInt32 = 0,
            listenSelection: Bool = true
        ) {
            let v = d.intern(value)
            d.edit(
                NvTextInputTables.TextInput.key, words: NvTextInputTables.TextInput.words,
                sparse: true, defaults: NvTextInputTables.TextInput.defaults, node, primary: true
            ) {
                $0[Int(NvTextInputTables.TextInput.eventsWord)] =
                    NvTextInputTables.TextInput.Listeners.change
                    | (listenSelection ? NvTextInputTables.TextInput.Listeners.selectionChange : 0)
                NvSwiftUISceneDouble.putStr(&$0, NvTextInputTables.TextInput.value, v)
                NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.multiline, multiline ? 1 : 0)
                NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.valueGen, valueGen)
                NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.selectionStart, selStart)
                NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.selectionEnd, selEnd)
                NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.selectionGen, selGen)
            }
            d.frameId += 1
        }

        publish(multi, value: "a🚀你b", multiline: true, selStart: 8, selEnd: 2, selGen: 1)
        publish(single, value: "a🚀你b", multiline: false, selStart: 1, selEnd: 5, selGen: 1)

        let comp = NvTextInputOverlayComponent()
        let registry = NvSwiftUIComponentRegistry(overlays: [comp])
        let controller = try d.makeController(surfaceId: 81, components: registry)
        controller.store.sync()

        func firstSubview<T: NSView>(of type: T.Type, in view: NSView) -> T? {
            if let hit = view as? T { return hit }
            for sub in view.subviews {
                if let hit = firstSubview(of: type, in: sub) { return hit }
            }
            return nil
        }

        // 1. Multiline NSTextView: controlled selection_gen=1 (backward + mid-emoji 8..2 -> UTF-16 [1, 3])
        //    applies without echoing SelectionChange.
        let overlays1 = controller.store.sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays
        let hostMulti = NSHostingView(rootView: comp.makeView(descriptor: overlays1[0], controller: controller))
        hostMulti.frame = NSRect(x: 0, y: 0, width: 200, height: 50)
        hostMulti.layoutSubtreeIfNeeded()
        let tv = try XCTUnwrap(firstSubview(of: NvPlatformNSTextView.self, in: hostMulti))
        XCTAssertEqual(tv.string, "a🚀你b")
        XCTAssertEqual(tv.selectedRange(), NSRange(location: 1, length: 3))
        XCTAssertTrue(d.dispatchedRecords.isEmpty)

        // Genuine user caret move emits SelectionChange(5, 5) with p2 == 1.
        d.dispatchedRecords.removeAll()
        d.dispatchedBatches.removeAll()
        tv.setSelectedRange(NSRange(location: 3, length: 0))
        XCTAssertEqual(d.dispatchedRecords.count, 1)
        XCTAssertEqual(d.dispatchedRecords[0].first?.event, NvTextInputTables.TextInput.Event.selectionChange.rawValue)
        XCTAssertEqual(d.dispatchedRecords[0].first?.p0, 5)
        XCTAssertEqual(d.dispatchedRecords[0].first?.p1, 5)
        XCTAssertEqual(d.dispatchedRecords[0].first?.p2, nvTextInputEventSelectionPresent)

        // Duplicate selection notification is echo-suppressed.
        d.dispatchedRecords.removeAll()
        NotificationCenter.default.post(name: NSTextView.didChangeSelectionNotification, object: tv)
        XCTAssertTrue(d.dispatchedRecords.isEmpty)

        // User edit attaches [anchor, focus, 1, 0, 0, 0] atomically on Change.
        let multiCoord = try XCTUnwrap(tv.delegate as? NvMacTextInputRepresentable.Coordinator)
        d.dispatchedRecords.removeAll()
        tv.string = "a🚀你b!"
        tv.setSelectedRange(NSRange(location: 5, length: 1)) // '!' -> UTF-8 [9, 10]
        d.dispatchedRecords.removeAll()
        multiCoord.handleTextViewEdit(tv)
        XCTAssertEqual(d.dispatchedRecords.count, 1)
        let changeRec = try XCTUnwrap(d.dispatchedRecords[0].first)
        XCTAssertEqual(changeRec.event, NvTextInputTables.TextInput.Event.change.rawValue)
        XCTAssertEqual(changeRec.p0, 9)
        XCTAssertEqual(changeRec.p1, 10)
        XCTAssertEqual(changeRec.p2, nvTextInputEventSelectionPresent)

        // Atomic value_gen + selection_gen bump applies selection against the new text.
        publish(multi, value: "a🚀你b!?", multiline: true, valueGen: 1, selStart: 10, selEnd: 11, selGen: 2)
        controller.store.sync()
        let overlays2 = controller.store.sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays
        d.dispatchedRecords.removeAll()
        hostMulti.rootView = comp.makeView(descriptor: overlays2[0], controller: controller)
        hostMulti.layoutSubtreeIfNeeded()
        XCTAssertEqual(tv.string, "a🚀你b!?")
        XCTAssertEqual(tv.selectedRange(), NSRange(location: 6, length: 1))
        XCTAssertTrue(d.dispatchedRecords.isEmpty)

        // 2. Single-line NSTextField: unfocused selection_gen=1 defers until field editor attaches,
        //    then field-editor selection moves emit SelectionChange.
        let hostSingle = NSHostingView(rootView: comp.makeView(descriptor: overlays1[1], controller: controller))
        hostSingle.frame = NSRect(x: 0, y: 0, width: 200, height: 36)
        hostSingle.layoutSubtreeIfNeeded()
        let field = try XCTUnwrap(firstSubview(of: NSTextField.self, in: hostSingle))
        let win = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 240, height: 80),
            styleMask: [.titled], backing: .buffered, defer: false
        )
        win.contentView = hostSingle
        XCTAssertTrue(win.makeFirstResponder(field))
        let editor = try XCTUnwrap(field.currentEditor() as? NSTextView)
        let singleCoord = try XCTUnwrap(field.delegate as? NvMacTextInputRepresentable.Coordinator)
        d.dispatchedRecords.removeAll()
        singleCoord.controlTextDidBeginEditing(
            Notification(name: NSControl.textDidBeginEditingNotification, object: field, userInfo: ["NSFieldEditor": editor])
        )
        // Pending [1, 5] ('🚀') -> UTF-16 [1, 2] applied on begin editing with zero SelectionChange echo.
        XCTAssertEqual(editor.selectedRange(), NSRange(location: 1, length: 2))
        XCTAssertTrue(d.dispatchedRecords.flatMap { $0 }.allSatisfy {
            $0.event != NvTextInputTables.TextInput.Event.selectionChange.rawValue
        })

        // User moves caret in field editor to UTF-16 4 ('b' -> UTF-8 8) -> emits SelectionChange(8, 8).
        d.dispatchedRecords.removeAll()
        editor.setSelectedRange(NSRange(location: 4, length: 0))
        XCTAssertEqual(d.dispatchedRecords.count, 1)
        XCTAssertEqual(d.dispatchedRecords[0].first?.event, NvTextInputTables.TextInput.Event.selectionChange.rawValue)
        XCTAssertEqual(d.dispatchedRecords[0].first?.p0, 8)
        XCTAssertEqual(d.dispatchedRecords[0].first?.p1, 8)
        XCTAssertEqual(d.dispatchedRecords[0].first?.p2, nvTextInputEventSelectionPresent)

        // IME marked text suppresses SelectionChange on field editor.
        d.dispatchedRecords.removeAll()
        editor.setMarkedText("ni", selectedRange: NSRange(location: 2, length: 0), replacementRange: NSRange(location: 4, length: 0))
        NotificationCenter.default.post(name: NSTextView.didChangeSelectionNotification, object: editor)
        XCTAssertTrue(d.dispatchedRecords.isEmpty)

        // When Listeners.selectionChange is OFF, field editor caret move emits nothing.
        publish(single, value: "a🚀你b", multiline: false, selStart: 0, selEnd: 0, selGen: 0, listenSelection: false)
        controller.store.sync()
        let overlays3 = controller.store.sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays
        editor.unmarkText()
        editor.string = "a🚀你b"
        hostSingle.rootView = comp.makeView(descriptor: overlays3[1], controller: controller)
        hostSingle.layoutSubtreeIfNeeded()
        d.dispatchedRecords.removeAll()
        editor.setSelectedRange(NSRange(location: 3, length: 0))
        XCTAssertTrue(d.dispatchedRecords.isEmpty)

        singleCoord.controlTextDidEndEditing(Notification(name: NSControl.textDidEndEditingNotification, object: field))
        _ = win
    }
    #endif
}
