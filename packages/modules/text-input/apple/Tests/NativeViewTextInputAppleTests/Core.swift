import Foundation
import NativeViewHost
import XCTest
@testable import NativeViewTextInputApple

final class NativeViewTextInputAppleTests: XCTestCase {
    func testGeneratedTablesEventsAndValueSets() {
        XCTAssertEqual(NvTextInputTables.all.count, 2)
        XCTAssertEqual(NvTextInputTables.all[0].name, "nv.text_input")
        XCTAssertEqual(NvTextInputTables.all[1].name, "nv.text_region")
        XCTAssertEqual(NvTextInputTables.TextInput.words, 24)
        XCTAssertFalse(NvTextInputTables.TextInput.dense)
        XCTAssertEqual(NvTextInputTables.TextInput.eventsWord, 0)

        XCTAssertEqual(NvTextInputTables.TextInput.Event.change.rawValue, 0)
        XCTAssertEqual(NvTextInputTables.TextInput.Event.submit.rawValue, 1)
        XCTAssertEqual(NvTextInputTables.TextInput.Event.compositionStart.rawValue, 2)
        XCTAssertEqual(NvTextInputTables.TextInput.Event.compositionUpdate.rawValue, 3)
        XCTAssertEqual(NvTextInputTables.TextInput.Event.compositionEnd.rawValue, 4)
        XCTAssertEqual(NvTextInputTables.TextInput.Event.selectionChange.rawValue, 5)
        XCTAssertEqual(NvTextInputTables.TextInput.Event.selectionRect.rawValue, 6)

        XCTAssertEqual(NvTextInputTables.TextInput.Event.change.eventBit, NvTextInputTables.TextInput.Listeners.change)
        XCTAssertEqual(NvTextInputTables.TextInput.Event.submit.eventBit, NvTextInputTables.TextInput.Listeners.submit)
        XCTAssertEqual(NvTextInputTables.TextInput.Event.compositionStart.eventBit, NvTextInputTables.TextInput.Listeners.compositionStart)
        XCTAssertEqual(NvTextInputTables.TextInput.Event.compositionUpdate.eventBit, NvTextInputTables.TextInput.Listeners.compositionUpdate)
        XCTAssertEqual(NvTextInputTables.TextInput.Event.compositionEnd.eventBit, NvTextInputTables.TextInput.Listeners.compositionEnd)
        XCTAssertEqual(NvTextInputTables.TextInput.Event.selectionChange.eventBit, NvTextInputTables.TextInput.Listeners.selectionChange)
        XCTAssertEqual(NvTextInputTables.TextInput.Event.selectionRect.eventBit, NvTextInputTables.TextInput.Listeners.selectionRect)

        let sampleRect = NvTextSelectionRect(x: 12.5, y: 24.0, width: 48.0, height: 18.0, isRange: true, clipped: false, rtl: true, composing: true, queryGen: 3)
        XCTAssertEqual(NvTextSelectionRect.decodePayload(sampleRect.encodePayload()), sampleRect)
        var rectTracker = NvControlledSelectionRect()
        let liveRect = NvTextSelectionRect(x: 8.0, y: 10.0, width: 2.0, height: 16.0)
        XCTAssertTrue(rectTracker.shouldEmit(liveRect))
        XCTAssertFalse(rectTracker.shouldEmit(liveRect))
        rectTracker.onUnsubscribed()
        XCTAssertTrue(rectTracker.shouldEmit(liveRect))
        XCTAssertTrue(rectTracker.shouldRunQuery(1))
        XCTAssertFalse(rectTracker.shouldRunQuery(1))
        XCTAssertFalse(rectTracker.shouldRunQuery(0))
        XCTAssertTrue(rectTracker.shouldRunQuery(1))

        XCTAssertEqual(NativeViewTextInputApple.NvInputKind.allCases.count, 10)
        XCTAssertEqual(NativeViewTextInputApple.NvInputMode.allCases.count, 7)
        XCTAssertEqual(NativeViewTextInputApple.NvAutofillHint.allCases.count, 16)
    }

    func testHintsResolutionAndPlatformMappings() {
        // Mode falls back to InputKind when InputMode is .text.
        let emailResolved = NvTextInputHints.resolve(NvTextInputHintInput(inputKind: .email))
        XCTAssertEqual(emailResolved.effectiveMode, .email)
        XCTAssertEqual(emailResolved.keyboard, .email)
        XCTAssertEqual(emailResolved.autocap, .none)
        XCTAssertEqual(emailResolved.autocorrect, .no)
        XCTAssertEqual(emailResolved.returnKey, .done)

        // Explicit InputMode overrides InputKind.
        let pinResolved = NvTextInputHints.resolve(
            NvTextInputHintInput(inputKind: .password, inputMode: .numeric, secure: true)
        )
        XCTAssertEqual(pinResolved.effectiveMode, .numeric)
        XCTAssertEqual(pinResolved.keyboard, .numberPad)
        XCTAssertEqual(pinResolved.autocap, .none)
        XCTAssertEqual(pinResolved.autocorrect, .no)

        // Search input sets .webSearch keyboard and .search return key unless multiline.
        let searchSingle = NvTextInputHints.resolve(NvTextInputHintInput(inputKind: .search))
        XCTAssertEqual(searchSingle.keyboard, .webSearch)
        XCTAssertEqual(searchSingle.returnKey, .search)
        let searchMulti = NvTextInputHints.resolve(NvTextInputHintInput(inputKind: .search, multiline: true))
        XCTAssertEqual(searchMulti.returnKey, .default)

        // Autofill off suppresses inline prediction and autocorrect.
        let noAutofill = NvTextInputHints.resolve(NvTextInputHintInput(autofill: .off))
        XCTAssertTrue(noAutofill.suppressInlinePrediction)
        XCTAssertEqual(noAutofill.autocorrect, .no)

        // Name autofill capitalizes words unless secure.
        let nameResolved = NvTextInputHints.resolve(NvTextInputHintInput(autofill: .name))
        XCTAssertEqual(nameResolved.autocap, .words)
        XCTAssertEqual(nameResolved.autocorrect, .default)
        let secureName = NvTextInputHints.resolve(NvTextInputHintInput(autofill: .name, secure: true))
        XCTAssertEqual(secureName.autocap, .none)

        // Grapheme-aware maxLength replacement guard (emoji counts as 1 grapheme).
        XCTAssertTrue(NvTextInputHints.shouldAllowReplacement(
            current: "ab", range: NSRange(location: 2, length: 0), replacement: "👍", maxLength: 3, hasMarkedText: false
        ))
        XCTAssertFalse(NvTextInputHints.shouldAllowReplacement(
            current: "ab👍", range: NSRange(location: 4, length: 0), replacement: "x", maxLength: 3, hasMarkedText: false
        ))
        XCTAssertTrue(NvTextInputHints.shouldAllowReplacement(
            current: "ab👍", range: NSRange(location: 4, length: 0), replacement: "x", maxLength: 3, hasMarkedText: true
        ))
        // Negative / NSNotFound NSRange guards must never trap in NSString.replacingCharacters.
        XCTAssertTrue(NvTextInputHints.shouldAllowReplacement(
            current: "abc", range: NSRange(location: -1, length: 0), replacement: "x", maxLength: 3, hasMarkedText: false
        ))
        XCTAssertTrue(NvTextInputHints.shouldAllowReplacement(
            current: "abc", range: NSRange(location: 0, length: -1), replacement: "x", maxLength: 3, hasMarkedText: false
        ))
        XCTAssertTrue(NvTextInputHints.shouldAllowReplacement(
            current: "abc", range: NSRange(location: NSNotFound, length: 0), replacement: "x", maxLength: 3, hasMarkedText: false
        ))

        #if os(macOS)
        XCTAssertNil(NvTextInputHints.macContentType(for: nil))
        XCTAssertNil(NvTextInputHints.macContentType(for: .off))
        XCTAssertEqual(NvTextInputHints.macContentType(for: .username), .username)
        XCTAssertEqual(NvTextInputHints.macContentType(for: .currentPassword), .password)
        XCTAssertEqual(NvTextInputHints.macContentType(for: .oneTimeCode), .oneTimeCode)
        if #available(macOS 14.0, *) {
            XCTAssertEqual(NvTextInputHints.macContentType(for: .email), .emailAddress)
            XCTAssertEqual(NvTextInputHints.macContentType(for: .ccNumber), .creditCardNumber)
            XCTAssertEqual(NvTextInputHints.macContentType(for: .ccCsc), .creditCardSecurityCode)
        }
        #endif
    }

    func testControlledTextSyncAsyncValueGenAndIme() {
        let state = NvControlledTextState()
        XCTAssertTrue(state.shouldApplyAppValue("hello", valueGen: 0, currentShownText: "", hasMarkedText: false))
        XCTAssertFalse(state.shouldApplyAppValue("hello", valueGen: 0, currentShownText: "hello", hasMarkedText: false))

        // Sync edit + reject write-back via processNativeEdit.
        var shown = "hello"
        var dispatched: [NvTextInputAction] = []
        state.processNativeEdit(
            currentText: "hello!",
            hasMarkedText: false,
            markedText: nil,
            maxLength: 0,
            isSynchronous: true,
            dispatch: { dispatched.append(contentsOf: $0) },
            readAppValue: { "hello" },
            writeText: { shown = $0 }
        )
        XCTAssertEqual(dispatched, [.textChange("hello!")])
        XCTAssertEqual(shown, "hello")

        // Async in-flight echo suppression + value_gen forced reset.
        XCTAssertEqual(state.handleUserEdit(newText: "hello1", hasMarkedText: false, markedText: nil), [.textChange("hello1")])
        XCTAssertEqual(state.handleUserEdit(newText: "hello12", hasMarkedText: false, markedText: nil), [.textChange("hello12")])
        XCTAssertFalse(state.shouldApplyAppValue("hello1", valueGen: 0, currentShownText: "hello12", hasMarkedText: false))
        XCTAssertFalse(state.shouldApplyAppValue("hello12", valueGen: 0, currentShownText: "hello12", hasMarkedText: false))
        XCTAssertTrue(state.shouldApplyAppValue("hello12", valueGen: 1, currentShownText: "local_override", hasMarkedText: false))
        XCTAssertEqual(state.lastValueGen, 1)

        // IME composition lifecycle + deferred app value flush + blur closes composition.
        XCTAssertEqual(state.handleFocusChange(true), [.focus])
        XCTAssertEqual(state.handleUserEdit(newText: "hello12n", hasMarkedText: true, markedText: "n"), [.compositionStart("n")])
        XCTAssertEqual(state.handleUserEdit(newText: "hello12ni", hasMarkedText: true, markedText: "ni"), [.compositionUpdate("ni")])
        XCTAssertNil(state.handleSubmit(currentText: "hello12ni", hasMarkedText: true))
        XCTAssertFalse(state.shouldApplyAppValue("server_reset", valueGen: 2, currentShownText: "hello12ni", hasMarkedText: true))
        XCTAssertEqual(
            state.handleUserEdit(newText: "hello12你", hasMarkedText: false, markedText: nil),
            [.compositionEnd("你"), .textChange("hello12你")]
        )
        XCTAssertEqual(state.handleUserEdit(newText: "hello12你a", hasMarkedText: true, markedText: "a"), [.compositionStart("a")])
        XCTAssertEqual(state.handleFocusChange(false), [.compositionEnd(""), .blur])

        // Nested withHostWrite suppresses user edit callbacks.
        state.withHostWrite {
            XCTAssertTrue(state.isWritingFromHost)
            XCTAssertTrue(state.handleUserEdit(newText: "ignored", hasMarkedText: false, markedText: nil).isEmpty)
        }
        XCTAssertFalse(state.isWritingFromHost)

        // EventBatchBuilder wire push routes through pushTableEventText with generated NvTextInputTables constants.
        var batch = EventBatchBuilder()
        let node = NodeId(index: 7, generation: 1)
        let actions: [NvTextInputAction] = [
            .focus,
            .textChange("ok"),
            .submit("ok"),
            .compositionStart("n"),
            .compositionUpdate("ni"),
            .compositionEnd("漢"),
            .blur,
        ]
        for (i, action) in actions.enumerated() {
            action.push(into: &batch, surface: 1, node: node, timestamp: UInt64(100 + i))
        }
        XCTAssertEqual(batch.count, actions.count)
        batch.withValidated { reader in
            XCTAssertEqual(reader.count, actions.count)
            let focusRec = reader.record(at: 0)!
            XCTAssertEqual(focusRec.surface, 1)
            XCTAssertEqual(focusRec.node, node.raw)
            XCTAssertEqual(focusRec.timestamp, 100)
            XCTAssertEqual(focusRec.event, InteractionEventId.focus.rawValue)

            let expectedTextEvents: [(Int, NvTextInputTables.TextInput.Event, String)] = [
                (1, .change, "ok"),
                (2, .submit, "ok"),
                (3, .compositionStart, "n"),
                (4, .compositionUpdate, "ni"),
                (5, .compositionEnd, "漢"),
            ]
            for (idx, ev, text) in expectedTextEvents {
                let rec = reader.record(at: idx)!
                XCTAssertEqual(rec.table, NvTextInputTables.TextInput.key)
                XCTAssertEqual(rec.surface, 1)
                XCTAssertEqual(rec.node, node.raw)
                XCTAssertEqual(rec.timestamp, UInt64(100 + idx))
                XCTAssertEqual(rec.event, ev.rawValue)
                XCTAssertEqual(rec.flags, .utf8Bytes)
                XCTAssertEqual(reader.text(at: idx), text)
            }

            let blurRec = reader.record(at: 6)!
            XCTAssertEqual(blurRec.event, InteractionEventId.blur.rawValue)
        }
        XCTAssertEqual(NvTextInputAction.textChange("ok").textInputEvent, .change)
        XCTAssertEqual(NvTextInputAction.submit("ok").textInputEvent, .submit)
        XCTAssertEqual(NvTextInputAction.compositionEnd("漢").textInputEvent, .compositionEnd)
        XCTAssertNil(NvTextInputAction.focus.textInputEvent)
    }

    func testDeferredFlushMaxLengthCompositionAndRaces() {
        // 1. Deferred flush branch in processNativeEdit: app publishes a deferred value during
        //    composition, then composition cancels back to `dispatched` (no `.textChange`), so
        //    `pendingAppValue` flushes immediately into `writeText`.
        let deferredState = NvControlledTextState()
        XCTAssertTrue(deferredState.shouldApplyAppValue("base", valueGen: 0, currentShownText: "", hasMarkedText: false))
        XCTAssertEqual(
            deferredState.handleUserEdit(newText: "basea", hasMarkedText: true, markedText: "a"),
            [.compositionStart("a")]
        )
        XCTAssertFalse(deferredState.shouldApplyAppValue("server_reset", valueGen: 1, currentShownText: "basea", hasMarkedText: true))
        var flushed = "base"
        var dispatched: [NvTextInputAction] = []
        deferredState.processNativeEdit(
            currentText: "base",
            hasMarkedText: false,
            markedText: nil,
            maxLength: 0,
            isSynchronous: false,
            dispatch: { dispatched.append(contentsOf: $0) },
            readAppValue: { nil },
            writeText: { flushed = $0 }
        )
        XCTAssertEqual(dispatched, [.compositionEnd("")])
        XCTAssertEqual(flushed, "server_reset")
        XCTAssertEqual(deferredState.appValue, "server_reset")
        XCTAssertEqual(deferredState.lastValueGen, 1)

        // 2. reconcileSynchronousAnswer while composing clears stale pendingValueGen so an old
        //    generation token cannot pair with a newer answer.
        let genState = NvControlledTextState()
        XCTAssertTrue(genState.shouldApplyAppValue("init", valueGen: 5, currentShownText: "", hasMarkedText: false))
        XCTAssertEqual(genState.handleUserEdit(newText: "inita", hasMarkedText: true, markedText: "a"), [.compositionStart("a")])
        XCTAssertFalse(genState.shouldApplyAppValue("old_deferred", valueGen: 99, currentShownText: "inita", hasMarkedText: true))
        XCTAssertNil(genState.reconcileSynchronousAnswer(appValue: "init", hasMarkedText: true))
        var genFlushed = "init"
        genState.processNativeEdit(
            currentText: "init",
            hasMarkedText: false,
            markedText: nil,
            maxLength: 0,
            isSynchronous: false,
            dispatch: { _ in },
            readAppValue: { nil },
            writeText: { genFlushed = $0 }
        )
        XCTAssertEqual(genFlushed, "init")
        XCTAssertEqual(genState.lastValueGen, 5)

        // 3. processNativeEdit enforces maxLength truncation and updates valueGen via readValueGen.
        let maxState = NvControlledTextState()
        XCTAssertTrue(maxState.shouldApplyAppValue("", valueGen: 0, currentShownText: "", hasMarkedText: false))
        var truncatedShown = "abcdef"
        var maxDispatched: [NvTextInputAction] = []
        maxState.processNativeEdit(
            currentText: "abcdef",
            hasMarkedText: false,
            markedText: nil,
            maxLength: 3,
            isSynchronous: true,
            dispatch: { maxDispatched.append(contentsOf: $0) },
            readAppValue: { "abc" },
            readValueGen: { 7 },
            writeText: { truncatedShown = $0 }
        )
        XCTAssertEqual(truncatedShown, "abc")
        XCTAssertEqual(maxDispatched, [.textChange("abc")])
        XCTAssertEqual(maxState.lastValueGen, 7)

        // 4. reconcileEndedCompositionIfNeeded & handleSubmitActions.
        let compState = NvControlledTextState()
        XCTAssertTrue(compState.shouldApplyAppValue("hi", valueGen: 0, currentShownText: "", hasMarkedText: false))
        XCTAssertEqual(compState.handleUserEdit(newText: "hiあ", hasMarkedText: true, markedText: "あ"), [.compositionStart("あ")])
        XCTAssertTrue(compState.reconcileEndedCompositionIfNeeded(currentText: "hiあ", hasMarkedText: true).isEmpty)
        XCTAssertEqual(
            compState.reconcileEndedCompositionIfNeeded(currentText: "hi漢", hasMarkedText: false),
            [.compositionEnd("漢"), .textChange("hi漢")]
        )
        XCTAssertTrue(compState.reconcileEndedCompositionIfNeeded(currentText: "hi漢", hasMarkedText: false).isEmpty)

        XCTAssertEqual(compState.handleUserEdit(newText: "hi漢a", hasMarkedText: true, markedText: "a"), [.compositionStart("a")])
        XCTAssertTrue(compState.handleSubmitActions(currentText: "hi漢a", hasMarkedText: true).isEmpty)
        XCTAssertEqual(
            compState.handleSubmitActions(currentText: "hi漢字", hasMarkedText: false),
            [.compositionEnd("字"), .textChange("hi漢字"), .submit("hi漢字")]
        )

        // 5. Same-gen `A -> B -> A` echo race + explicit generation-bumped reset to intermediate edit.
        let raceState = NvControlledTextState()
        XCTAssertTrue(raceState.shouldApplyAppValue("A", valueGen: 0, currentShownText: "", hasMarkedText: false))
        XCTAssertEqual(raceState.handleUserEdit(newText: "B", hasMarkedText: false, markedText: nil), [.textChange("B")])
        XCTAssertEqual(raceState.handleUserEdit(newText: "A", hasMarkedText: false, markedText: nil), [.textChange("A")])
        XCTAssertFalse(raceState.shouldApplyAppValue("A", valueGen: 0, currentShownText: "A", hasMarkedText: false))
        XCTAssertFalse(raceState.shouldApplyAppValue("B", valueGen: 0, currentShownText: "A", hasMarkedText: false))
        XCTAssertFalse(raceState.shouldApplyAppValue("A", valueGen: 0, currentShownText: "A", hasMarkedText: false))
        XCTAssertTrue(raceState.shouldApplyAppValue("C", valueGen: 0, currentShownText: "A", hasMarkedText: false))

        // Explicit bumped valueGen reset to intermediate edit (`A@0 -> B -> C -> B@1`) resets to B
        // and clears echo queue.
        let resetState = NvControlledTextState()
        XCTAssertTrue(resetState.shouldApplyAppValue("A", valueGen: 0, currentShownText: "", hasMarkedText: false))
        XCTAssertEqual(resetState.handleUserEdit(newText: "B", hasMarkedText: false, markedText: nil), [.textChange("B")])
        XCTAssertEqual(resetState.handleUserEdit(newText: "C", hasMarkedText: false, markedText: nil), [.textChange("C")])
        XCTAssertTrue(resetState.shouldApplyAppValue("B", valueGen: 1, currentShownText: "C", hasMarkedText: false))
        XCTAssertEqual(resetState.appValue, "B")
        XCTAssertEqual(resetState.dispatched, "B")
        XCTAssertEqual(resetState.lastValueGen, 1)
        XCTAssertTrue(resetState.shouldApplyAppValue("C", valueGen: 1, currentShownText: "B", hasMarkedText: false))

        // ABA & repeated resets (`A@0 -> user B -> app B@1 -> user C -> app B@2`).
        let repState = NvControlledTextState()
        XCTAssertTrue(repState.shouldApplyAppValue("A", valueGen: 0, currentShownText: "", hasMarkedText: false))
        XCTAssertEqual(repState.handleUserEdit(newText: "B", hasMarkedText: false, markedText: nil), [.textChange("B")])
        XCTAssertFalse(repState.shouldApplyAppValue("B", valueGen: 1, currentShownText: "B", hasMarkedText: false))
        XCTAssertEqual(repState.lastValueGen, 1)
        XCTAssertEqual(repState.handleUserEdit(newText: "C", hasMarkedText: false, markedText: nil), [.textChange("C")])
        XCTAssertTrue(repState.shouldApplyAppValue("B", valueGen: 2, currentShownText: "C", hasMarkedText: false))
        XCTAssertEqual(repState.appValue, "B")
        XCTAssertEqual(repState.lastValueGen, 2)

        // >32-edit FIFO overflow: e0 evicted, e1..e32 absorbed at same gen; bumped gen resets to e1.
        let fifo = NvControlledTextState()
        XCTAssertTrue(fifo.shouldApplyAppValue("", valueGen: 0, currentShownText: "", hasMarkedText: false))
        for i in 0...NvControlledTextState.maxInFlight {
            XCTAssertEqual(fifo.handleUserEdit(newText: "e\(i)", hasMarkedText: false, markedText: nil), [.textChange("e\(i)")])
        }
        XCTAssertFalse(fifo.shouldApplyAppValue("e1", valueGen: 0, currentShownText: "e32", hasMarkedText: false))
        XCTAssertFalse(fifo.shouldApplyAppValue("e32", valueGen: 0, currentShownText: "e32", hasMarkedText: false))
        XCTAssertTrue(fifo.shouldApplyAppValue("reset", valueGen: 0, currentShownText: "e32", hasMarkedText: false))

        let fifoGen = NvControlledTextState()
        XCTAssertTrue(fifoGen.shouldApplyAppValue("", valueGen: 0, currentShownText: "", hasMarkedText: false))
        for i in 0...NvControlledTextState.maxInFlight {
            XCTAssertEqual(fifoGen.handleUserEdit(newText: "e\(i)", hasMarkedText: false, markedText: nil), [.textChange("e\(i)")])
        }
        XCTAssertTrue(fifoGen.shouldApplyAppValue("e1", valueGen: 1, currentShownText: "e32", hasMarkedText: false))
        XCTAssertEqual(fifoGen.appValue, "e1")
        XCTAssertEqual(fifoGen.lastValueGen, 1)

        // Reverting selectionGen back to already-applied gen during IME clears stale deferred selection.
        let selState = NvControlledTextState()
        XCTAssertEqual(
            selState.shouldApplyAppSelection(NvTextSelection(anchor: 0, focus: 2), selectionGen: 1, currentShownText: "hello", hasMarkedText: false),
            NvTextSelection(anchor: 0, focus: 2)
        )
        XCTAssertNil(selState.shouldApplyAppSelection(NvTextSelection(anchor: 2, focus: 5), selectionGen: 2, currentShownText: "hello", hasMarkedText: true))
        XCTAssertNil(selState.shouldApplyAppSelection(NvTextSelection(anchor: 0, focus: 2), selectionGen: 1, currentShownText: "hello", hasMarkedText: true))
        XCTAssertNil(selState.takePendingSelection(currentShownText: "hello", hasMarkedText: false))
    }
}
