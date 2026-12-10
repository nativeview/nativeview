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

/// A single-line input mounted through `NSHostingView` in a live `NSWindow`: focus via
/// `makeFirstResponder` attaches the field editor exactly as a click or Tab does.
@MainActor
private final class LiveMacInput {
    let d = NvSwiftUISceneDouble.shared
    let node: NodeId
    let controller: NvSurfaceController
    let comp = NvTextInputOverlayComponent()
    let host: NSHostingView<AnyView>
    let window: NSWindow
    private(set) var field = NSTextField()

    init(value: String, readOnly: Bool = false, selection: (UInt32, UInt32, UInt32) = (0, 0, 0), surfaceId: UInt32) throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 240, height: 60))
        node = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 200, height: 36))
        d.setChildren(root, [node])
        controller = try d.makeController(surfaceId: surfaceId, components: NvSwiftUIComponentRegistry(overlays: [comp]))
        host = NSHostingView(rootView: AnyView(EmptyView()))
        host.frame = NSRect(x: 0, y: 0, width: 200, height: 36)
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 240, height: 80), styleMask: [.titled], backing: .buffered, defer: false)
        window.contentView = host
        publish(value: value, readOnly: readOnly, selection: selection)
        guard let mounted = Self.firstField(in: host) else { throw XCTSkip("no NSTextField mounted") }
        field = mounted
    }

    /// Publishes the node's `nv.text_input` row and re-renders the overlay.
    func publish(value: String, valueGen: UInt32 = 0, readOnly: Bool = false, selection: (UInt32, UInt32, UInt32) = (0, 0, 0)) {
        let v = d.intern(value)
        d.edit(
            NvTextInputTables.TextInput.key, words: NvTextInputTables.TextInput.words,
            sparse: true, defaults: NvTextInputTables.TextInput.defaults, node, primary: true
        ) {
            $0[Int(NvTextInputTables.TextInput.eventsWord)] =
                NvTextInputTables.TextInput.Listeners.change | NvTextInputTables.TextInput.Listeners.selectionChange
            NvSwiftUISceneDouble.putStr(&$0, NvTextInputTables.TextInput.value, v)
            NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.valueGen, valueGen)
            NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.readOnly, readOnly ? 1 : 0)
            NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.selectionStart, selection.0)
            NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.selectionEnd, selection.1)
            NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.selectionGen, selection.2)
        }
        d.frameId += 1
        controller.store.sync()
        let overlay = controller.store.sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays[0]
        host.rootView = comp.makeView(descriptor: overlay, controller: controller)
        host.layoutSubtreeIfNeeded()
    }

    func focus() throws -> NSTextView {
        XCTAssertTrue(window.makeFirstResponder(field))
        let editor = try XCTUnwrap(field.currentEditor() as? NSTextView)
        XCTAssertTrue(window.firstResponder === editor)
        return editor
    }

    var selectionChanges: [(UInt32, UInt32)] {
        d.dispatchedRecords.flatMap { $0 }.filter {
            $0.table == NvTextInputTables.TextInput.key
                && $0.event == NvTextInputTables.TextInput.Event.selectionChange.rawValue
        }.map { ($0.p0, $0.p1) }
    }

    var focusKinds: [NvEventKind] {
        d.dispatchedBatches.flatMap { $0 }.map(\.kind).filter { $0 == .focus || $0 == .blur }
    }

    func clearEvents() {
        d.dispatchedRecords.removeAll()
        d.dispatchedBatches.removeAll()
    }

    private static func firstField(in view: NSView) -> NSTextField? {
        if let hit = view as? NSTextField { return hit }
        for sub in view.subviews {
            if let hit = firstField(in: sub) { return hit }
        }
        return nil
    }
}

final class NativeViewTextInputSwiftUIFocusTests: XCTestCase {
    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    /// Focus reports focus and the live selection before any keystroke; caret moves follow.
    @MainActor
    func testFocusBeforeTypingEmitsSelectionChange() throws {
        let input = try LiveMacInput(value: "hello", surfaceId: 90)
        XCTAssertTrue(input.field is NvPlatformNSTextField)
        input.clearEvents()
        let editor = try input.focus()
        XCTAssertEqual(input.focusKinds, [.focus])
        XCTAssertEqual(input.selectionChanges.map { [$0.0, $0.1] }, [[0, 5]])  // focus selects all

        input.clearEvents()
        editor.setSelectedRange(NSRange(location: 2, length: 0))
        XCTAssertEqual(input.selectionChanges.map { [$0.0, $0.1] }, [[2, 2]])

        input.clearEvents()
        XCTAssertTrue(input.window.makeFirstResponder(nil))
        XCTAssertEqual(input.focusKinds, [.blur])
        let again = try input.focus()
        XCTAssertEqual(input.selectionChanges.map { [$0.0, $0.1] }, [[0, 5]])
        input.clearEvents()
        again.setSelectedRange(NSRange(location: 5, length: 0))
        XCTAssertEqual(input.selectionChanges.map { [$0.0, $0.1] }, [[5, 5]])
    }

    /// A read-only field is focusable and selectable (web `readonly`), never editable.
    @MainActor
    func testReadOnlyFieldFocusEmitsSelectionChange() throws {
        let input = try LiveMacInput(value: "world", readOnly: true, surfaceId: 91)
        XCTAssertFalse(input.field.isEditable)
        XCTAssertTrue(input.field.acceptsFirstResponder)
        input.clearEvents()
        let editor = try input.focus()
        XCTAssertFalse(editor.isEditable)
        XCTAssertEqual(input.focusKinds, [.focus])

        input.clearEvents()
        editor.setSelectedRange(NSRange(location: 1, length: 2))
        XCTAssertEqual(input.selectionChanges.map { [$0.0, $0.1] }, [[1, 3]])
        input.clearEvents()
        editor.insertText("zz", replacementRange: editor.selectedRange())
        XCTAssertEqual(input.field.stringValue, "world")
        XCTAssertTrue(input.d.dispatchedRecords.isEmpty)
        XCTAssertTrue(input.window.makeFirstResponder(nil))
        XCTAssertEqual(input.focusKinds, [.blur])
    }

    /// An unfocused controlled `selection_gen` applies on focus (again after blur), without echo.
    @MainActor
    func testUnfocusedSelectionGenFlushesOnFocus() throws {
        let input = try LiveMacInput(value: "hello world", selection: (6, 11, 1), surfaceId: 92)
        input.clearEvents()
        let editor = try input.focus()
        XCTAssertEqual(editor.selectedRange(), NSRange(location: 6, length: 5))
        XCTAssertTrue(input.selectionChanges.isEmpty)

        XCTAssertTrue(input.window.makeFirstResponder(nil))
        input.publish(value: "hello world", selection: (2, 2, 2))
        XCTAssertNil(input.field.currentEditor())
        input.clearEvents()
        let again = try input.focus()
        XCTAssertEqual(again.selectedRange(), NSRange(location: 2, length: 0))
        XCTAssertTrue(input.selectionChanges.isEmpty)
    }

    /// A synchronous app rejecting an edit while requesting a caret gets the caret clamped against
    /// the restored text, not the rejected empty text.
    @MainActor
    func testSyncRejectedEditAppliesRequestedSelection() throws {
        let input = try LiveMacInput(value: "hello", surfaceId: 93)
        let editor = try input.focus()
        input.d.onDispatchEvents = { batch in
            let isChange = batch.contains {
                if case let .tableText(_, eventId, _) = $0.payload {
                    return eventId == NvTextInputTables.TextInput.Event.change.rawValue
                }
                return false
            }
            guard isChange else { return }
            input.publish(value: "hello", selection: (3, 3, 1))
        }
        editor.selectAll(nil)
        editor.deleteBackward(nil)
        input.d.onDispatchEvents = nil
        XCTAssertEqual(input.field.stringValue, "hello")
        XCTAssertEqual(editor.selectedRange(), NSRange(location: 3, length: 0))
        input.clearEvents()
        NotificationCenter.default.post(name: NSTextView.didChangeSelectionNotification, object: editor)
        XCTAssertTrue(input.selectionChanges.isEmpty)
    }

    /// A programmatic `value` write (`selection_gen == 0`) moves the caret in UTF-8 terms: the
    /// echo baseline follows, so a user move back to the old offset is reported.
    @MainActor
    func testProgrammaticValueWriteResetsEchoBaseline() throws {
        let input = try LiveMacInput(value: "hello", surfaceId: 94)
        let editor = try input.focus()
        editor.setSelectedRange(NSRange(location: 2, length: 0))  // UTF-8 2
        input.clearEvents()
        input.publish(value: "\u{E9}ello", valueGen: 1)  // UTF-16 2 is now UTF-8 3
        XCTAssertEqual(input.field.stringValue, "\u{E9}ello")
        XCTAssertEqual(editor.selectedRange(), NSRange(location: 2, length: 0))
        XCTAssertTrue(input.selectionChanges.isEmpty)
        editor.setSelectedRange(NSRange(location: 1, length: 0))  // "é|" is UTF-8 2 again
        XCTAssertEqual(input.selectionChanges.map { [$0.0, $0.1] }, [[2, 2]])
    }

    /// Preserving the caret across a text write never splits a surrogate pair or grapheme.
    @MainActor
    func testPreservingSelectionClampsToComposedCharacters() throws {
        let input = try LiveMacInput(value: "abcdef", surfaceId: 95)
        let editor = try input.focus()
        func rewrite(_ before: String, _ sel: NSRange, _ after: String) -> NSRange {
            input.field.stringValue = before
            editor.setSelectedRange(sel)
            NvMacTextInputRepresentable.Coordinator.writePreservingSelection(after, to: input.field, editor: editor)
            XCTAssertEqual(input.field.stringValue, after)
            return editor.selectedRange()
        }
        XCTAssertEqual(rewrite("abcd", NSRange(location: 2, length: 0), "a🚀"), NSRange(location: 1, length: 0))
        XCTAssertEqual(rewrite("abcdef", NSRange(location: 2, length: 2), "a🚀🚀"), NSRange(location: 1, length: 4))
        XCTAssertEqual(rewrite("abcdef", NSRange(location: 6, length: 0), "🚀"), NSRange(location: 2, length: 0))
        XCTAssertEqual(rewrite("abc", NSRange(location: 1, length: 0), "e\u{301}x"), NSRange(location: 0, length: 0))
    }
}
#endif
