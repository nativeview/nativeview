import Foundation
import NativeViewHost
import XCTest
@testable import NativeViewTextInputApple

final class NativeViewTextInputSelectionTests: XCTestCase {
    func testGeneratedSelectionEventAndListenerBit() {
        XCTAssertEqual(NvTextInputTables.TextInput.Event.selectionChange.rawValue, 5)
        XCTAssertEqual(NvTextInputTables.TextInput.Listeners.selectionChange, 32)
        XCTAssertEqual(
            NvTextInputTables.TextInput.Event.selectionChange.eventBit,
            NvTextInputTables.TextInput.Listeners.selectionChange
        )
        XCTAssertEqual(NvTextInputAction.selectionChange(.collapsed(4)).textInputEvent, .selectionChange)
    }

    func testUtf8Utf16ClampingEmojiCjkAndSurrogates() {
        // "a🚀你b": 'a' [0..1, u16 0..1], '🚀' [1..5, u16 1..3], '你' [5..8, u16 3..4], 'b' [8..9, u16 4..5]
        let mixed = "a🚀你b"

        XCTAssertEqual(NvTextSelection.utf8ByteToUtf16Offset(in: mixed, byteOffset: 0), 0)
        XCTAssertEqual(NvTextSelection.utf8ByteToUtf16Offset(in: mixed, byteOffset: 1), 1)
        XCTAssertEqual(NvTextSelection.utf8ByteToUtf16Offset(in: mixed, byteOffset: 2), 1)
        XCTAssertEqual(NvTextSelection.utf8ByteToUtf16Offset(in: mixed, byteOffset: 4), 1)
        XCTAssertEqual(NvTextSelection.utf8ByteToUtf16Offset(in: mixed, byteOffset: 5), 3)
        XCTAssertEqual(NvTextSelection.utf8ByteToUtf16Offset(in: mixed, byteOffset: 7), 3)
        XCTAssertEqual(NvTextSelection.utf8ByteToUtf16Offset(in: mixed, byteOffset: 8), 4)
        XCTAssertEqual(NvTextSelection.utf8ByteToUtf16Offset(in: mixed, byteOffset: 9), 5)
        XCTAssertEqual(NvTextSelection.utf8ByteToUtf16Offset(in: mixed, byteOffset: 99), 5)

        XCTAssertEqual(NvTextSelection.utf16OffsetToUtf8Byte(in: mixed, utf16Offset: 0), 0)
        XCTAssertEqual(NvTextSelection.utf16OffsetToUtf8Byte(in: mixed, utf16Offset: 1), 1)
        XCTAssertEqual(NvTextSelection.utf16OffsetToUtf8Byte(in: mixed, utf16Offset: 2), 1) // mid-surrogate clamps down
        XCTAssertEqual(NvTextSelection.utf16OffsetToUtf8Byte(in: mixed, utf16Offset: 3), 5)
        XCTAssertEqual(NvTextSelection.utf16OffsetToUtf8Byte(in: mixed, utf16Offset: 4), 8)
        XCTAssertEqual(NvTextSelection.utf16OffsetToUtf8Byte(in: mixed, utf16Offset: 5), 9)
        XCTAssertEqual(NvTextSelection.utf16OffsetToUtf8Byte(in: mixed, utf16Offset: 99), 9)

        // Backward + mid-emoji selection converts to ordered NSRange covering [1..8] -> UTF-16 [1, 3].
        let backward = NvTextSelection(anchor: 8, focus: 2)
        XCTAssertEqual(backward.clamped(in: mixed), NvTextSelection(anchor: 8, focus: 1))
        XCTAssertEqual(backward.toUtf16Range(in: mixed), NSRange(location: 1, length: 3))
        XCTAssertEqual(
            NvTextSelection.fromUtf16Range(NSRange(location: 1, length: 3), in: mixed),
            NvTextSelection(anchor: 1, focus: 8)
        )
        XCTAssertEqual(
            NvTextSelection.fromUtf16Range(NSRange(location: 2, length: 0), in: mixed),
            NvTextSelection.collapsed(1)
        )
        XCTAssertNil(NvTextSelection.fromUtf16Range(NSRange(location: NSNotFound, length: 0), in: mixed))
        XCTAssertNil(NvTextSelection.fromUtf16Range(NSRange(location: -1, length: 2), in: mixed))
    }

    func testControlledSelectionGenEchoSuppressionImeAndWirePayloads() {
        let state = NvControlledTextState()
        let text = "a🚀你b"
        XCTAssertTrue(state.shouldApplyAppValue(text, valueGen: 0, currentShownText: "", hasMarkedText: false))

        // selectionGen == 0 is host-owned -> never applies.
        XCTAssertNil(state.shouldApplyAppSelection(
            NvTextSelection(anchor: 1, focus: 8), selectionGen: 0, currentShownText: text, hasMarkedText: false
        ))

        // Bump selectionGen -> 1 applies clamped backward selection and suppresses ordered echo.
        let applied1 = state.shouldApplyAppSelection(
            NvTextSelection(anchor: 8, focus: 2), selectionGen: 1, currentShownText: text, hasMarkedText: false
        )
        XCTAssertEqual(applied1, NvTextSelection(anchor: 8, focus: 1))
        XCTAssertEqual(state.lastSelectionGen, 1)
        XCTAssertTrue(state.handleUserSelectionChange(
            NvTextSelection(anchor: 1, focus: 8), hasMarkedText: false, listensSelectionChange: true
        ).isEmpty)

        // Same selectionGen == 1 does not re-apply.
        XCTAssertNil(state.shouldApplyAppSelection(
            NvTextSelection.collapsed(0), selectionGen: 1, currentShownText: text, hasMarkedText: false
        ))

        // Genuine user move emits SelectionChange when listening, silent when not listening.
        XCTAssertEqual(
            state.handleUserSelectionChange(.collapsed(5), hasMarkedText: false, listensSelectionChange: true),
            [.selectionChange(.collapsed(5))]
        )
        XCTAssertTrue(
            state.handleUserSelectionChange(.collapsed(5), hasMarkedText: false, listensSelectionChange: true).isEmpty
        )
        XCTAssertTrue(
            state.handleUserSelectionChange(.collapsed(9), hasMarkedText: false, listensSelectionChange: false).isEmpty
        )

        // Suppressed during host write and IME composition; controlled gen deferred during IME.
        state.withHostWrite {
            XCTAssertTrue(
                state.handleUserSelectionChange(.collapsed(0), hasMarkedText: false, listensSelectionChange: true).isEmpty
            )
        }
        XCTAssertEqual(
            state.handleUserEdit(newText: "a🚀你bn", hasMarkedText: true, markedText: "n"),
            [.compositionStart("n")]
        )
        XCTAssertTrue(
            state.handleUserSelectionChange(.collapsed(1), hasMarkedText: true, listensSelectionChange: true).isEmpty
        )
        XCTAssertNil(state.shouldApplyAppSelection(
            NvTextSelection(anchor: 0, focus: 5), selectionGen: 2, currentShownText: "a🚀你bn", hasMarkedText: true
        ))
        // Cancel IME back to original text -> deferred selectionGen=2 flushes via takePendingSelection.
        XCTAssertEqual(
            state.handleUserEdit(newText: text, hasMarkedText: false, markedText: nil, selection: .collapsed(9)),
            [.compositionEnd("")]
        )
        XCTAssertEqual(
            state.takePendingSelection(currentShownText: text, hasMarkedText: false),
            NvTextSelection(anchor: 0, focus: 5)
        )
        XCTAssertEqual(state.lastSelectionGen, 2)

        // Wire encoding verifies inline [anchor, focus, 1, 0, 0, 0] on both Change and SelectionChange.
        var batch = EventBatchBuilder()
        let node = NodeId(index: 3, generation: 1)
        NvTextInputAction.textChange(text, selection: NvTextSelection(anchor: 1, focus: 5))
            .push(into: &batch, surface: 1, node: node, timestamp: 100)
        NvTextInputAction.selectionChange(NvTextSelection(anchor: 8, focus: 1))
            .push(into: &batch, surface: 1, node: node, timestamp: 101)
        batch.withValidated { reader in
            XCTAssertEqual(reader.count, 2)
            let changeRec = reader.record(at: 0)!
            XCTAssertEqual(changeRec.table, NvTextInputTables.TextInput.key)
            XCTAssertEqual(changeRec.event, NvTextInputTables.TextInput.Event.change.rawValue)
            XCTAssertEqual(changeRec.flags, .utf8Bytes)
            XCTAssertEqual(reader.text(at: 0), text)
            XCTAssertEqual(changeRec.p0, 1)
            XCTAssertEqual(changeRec.p1, 5)
            XCTAssertEqual(changeRec.p2, nvTextInputEventSelectionPresent)
            XCTAssertEqual(changeRec.p3, 0)

            let selRec = reader.record(at: 1)!
            XCTAssertEqual(selRec.table, NvTextInputTables.TextInput.key)
            XCTAssertEqual(selRec.event, NvTextInputTables.TextInput.Event.selectionChange.rawValue)
            XCTAssertEqual(selRec.flags, [])
            XCTAssertEqual(selRec.bytesLen, 0)
            XCTAssertEqual(selRec.p0, 8)
            XCTAssertEqual(selRec.p1, 1)
            XCTAssertEqual(selRec.p2, nvTextInputEventSelectionPresent)
            XCTAssertEqual(selRec.p3, 0)
        }
    }

    func testPreservedUtf16RangeSnapsToComposedCharacters() {
        // Mid-surrogate caret snaps back; a selection ending mid-emoji widens to the whole emoji.
        XCTAssertEqual(NvTextSelection.preservedUtf16Range(NSRange(location: 2, length: 0), in: "a🚀"), NSRange(location: 1, length: 0))
        XCTAssertEqual(NvTextSelection.preservedUtf16Range(NSRange(location: 2, length: 2), in: "a🚀🚀"), NSRange(location: 1, length: 4))
        // Out of bounds clamps to the end; boundaries stay put; graphemes (e + U+0301) are atomic.
        XCTAssertEqual(NvTextSelection.preservedUtf16Range(NSRange(location: 6, length: 3), in: "🚀"), NSRange(location: 2, length: 0))
        XCTAssertEqual(NvTextSelection.preservedUtf16Range(NSRange(location: 3, length: 1), in: "a🚀bc"), NSRange(location: 3, length: 1))
        XCTAssertEqual(NvTextSelection.preservedUtf16Range(NSRange(location: 1, length: 0), in: "e\u{301}x"), NSRange(location: 0, length: 0))
        XCTAssertEqual(NvTextSelection.preservedUtf16Range(NSRange(location: NSNotFound, length: 0), in: "ab"), NSRange(location: 2, length: 0))
        XCTAssertEqual(NvTextSelection.preservedUtf16Range(NSRange(location: 1, length: Int.max), in: "abc"), NSRange(location: 1, length: 2))
    }

    /// A synchronous app rejects an edit and requests a caret while the `.textChange` is still
    /// being dispatched (an in-dispatch re-render): the request waits for the verdict and then
    /// clamps against the restored text instead of the rejected one.
    func testSyncRejectedEditDefersInDispatchSelectionUntilVerdict() {
        let state = NvControlledTextState()
        _ = state.shouldApplyAppValue("hello", valueGen: 0, currentShownText: "hello", hasMarkedText: false)
        var shown = ""
        var written: [NvTextSelection] = []
        state.processNativeEdit(
            currentText: "",
            hasMarkedText: false,
            markedText: nil,
            maxLength: 0,
            isSynchronous: true,
            dispatch: { _ in
                // In-dispatch re-render: the field still shows the rejected "".
                XCTAssertNil(state.shouldApplyAppSelection(
                    NvTextSelection.collapsed(3), selectionGen: 1, currentShownText: shown, hasMarkedText: false
                ))
            },
            readAppValue: { "hello" },
            readValueGen: { 0 },
            currentSelection: { .collapsed(UInt32(shown.utf8.count)) },
            readSelection: { (NvTextSelection.collapsed(3), 1) },
            writeText: { shown = $0 },
            writeSelection: { written.append($0); return true }
        )
        XCTAssertEqual(shown, "hello")
        XCTAssertEqual(written, [.collapsed(3)])
        XCTAssertEqual(state.lastSelectionGen, 1)
        XCTAssertEqual(state.lastSelection, .collapsed(3))
    }

    func testRecordHostSelectionResetsEchoBaseline() {
        let state = NvControlledTextState()
        XCTAssertEqual(state.handleUserSelectionChange(.collapsed(2), hasMarkedText: false, listensSelectionChange: true),
                       [.selectionChange(.collapsed(2))])
        state.recordHostSelection(NvTextSelection(anchor: 3, focus: 1))
        XCTAssertEqual(state.lastSelection, NvTextSelection(anchor: 1, focus: 3))
        XCTAssertEqual(state.handleUserSelectionChange(.collapsed(2), hasMarkedText: false, listensSelectionChange: true),
                       [.selectionChange(.collapsed(2))])
        state.recordHostSelection(nil)
        XCTAssertNil(state.lastSelection)
    }

    func testControlledSelectionRectDeduplicatesLiveAndResetsOnUnsubscribe() {
        var tracker = NvControlledSelectionRect()
        let liveA = NvTextSelectionRect(x: 12, y: 16, width: 2, height: 18, queryGen: 0)
        XCTAssertTrue(tracker.shouldEmit(liveA))
        XCTAssertFalse(tracker.shouldEmit(liveA))
        let explicitQ = NvTextSelectionRect(x: 12, y: 16, width: 2, height: 18, queryGen: 3)
        XCTAssertTrue(tracker.shouldEmit(explicitQ))
        tracker.onUnsubscribed()
        XCTAssertTrue(tracker.shouldEmit(liveA))
    }
}
