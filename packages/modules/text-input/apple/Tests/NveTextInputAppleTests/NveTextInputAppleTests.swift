import Foundation
import NveHost
import XCTest
@testable import NveTextInputApple

final class NveTextInputAppleTests: XCTestCase {
    func testGeneratedTablesEventsAndValueSets() {
        XCTAssertEqual(NveTextInputTables.all.count, 1)
        XCTAssertEqual(NveTextInputTables.all[0].name, "nve.text_input")
        XCTAssertEqual(NveTextInputTables.TextInput.words, 13)
        XCTAssertFalse(NveTextInputTables.TextInput.dense)
        XCTAssertEqual(NveTextInputTables.TextInput.eventsWord, 0)

        XCTAssertEqual(NveTextInputTables.TextInput.Event.change.rawValue, 0)
        XCTAssertEqual(NveTextInputTables.TextInput.Event.submit.rawValue, 1)
        XCTAssertEqual(NveTextInputTables.TextInput.Event.compositionStart.rawValue, 2)
        XCTAssertEqual(NveTextInputTables.TextInput.Event.compositionUpdate.rawValue, 3)
        XCTAssertEqual(NveTextInputTables.TextInput.Event.compositionEnd.rawValue, 4)

        XCTAssertEqual(NveTextInputTables.TextInput.Event.change.eventBit, NveTextInputTables.TextInput.Listeners.change)
        XCTAssertEqual(NveTextInputTables.TextInput.Event.submit.eventBit, NveTextInputTables.TextInput.Listeners.submit)
        XCTAssertEqual(NveTextInputTables.TextInput.Event.compositionStart.eventBit, NveTextInputTables.TextInput.Listeners.compositionStart)
        XCTAssertEqual(NveTextInputTables.TextInput.Event.compositionUpdate.eventBit, NveTextInputTables.TextInput.Listeners.compositionUpdate)
        XCTAssertEqual(NveTextInputTables.TextInput.Event.compositionEnd.eventBit, NveTextInputTables.TextInput.Listeners.compositionEnd)

        XCTAssertEqual(NveTextInputApple.NveInputKind.allCases.count, 10)
        XCTAssertEqual(NveTextInputApple.NveInputMode.allCases.count, 7)
        XCTAssertEqual(NveTextInputApple.NveAutofillHint.allCases.count, 16)
    }

    func testHintsResolutionAndPlatformMappings() {
        // Mode falls back to InputKind when InputMode is .text.
        let emailResolved = NveTextInputHints.resolve(NveTextInputHintInput(inputKind: .email))
        XCTAssertEqual(emailResolved.effectiveMode, .email)
        XCTAssertEqual(emailResolved.keyboard, .email)
        XCTAssertEqual(emailResolved.autocap, .none)
        XCTAssertEqual(emailResolved.autocorrect, .no)
        XCTAssertEqual(emailResolved.returnKey, .done)

        // Explicit InputMode overrides InputKind.
        let pinResolved = NveTextInputHints.resolve(
            NveTextInputHintInput(inputKind: .password, inputMode: .numeric, secure: true)
        )
        XCTAssertEqual(pinResolved.effectiveMode, .numeric)
        XCTAssertEqual(pinResolved.keyboard, .numberPad)
        XCTAssertEqual(pinResolved.autocap, .none)
        XCTAssertEqual(pinResolved.autocorrect, .no)

        // Search input sets .webSearch keyboard and .search return key unless multiline.
        let searchSingle = NveTextInputHints.resolve(NveTextInputHintInput(inputKind: .search))
        XCTAssertEqual(searchSingle.keyboard, .webSearch)
        XCTAssertEqual(searchSingle.returnKey, .search)
        let searchMulti = NveTextInputHints.resolve(NveTextInputHintInput(inputKind: .search, multiline: true))
        XCTAssertEqual(searchMulti.returnKey, .default)

        // Autofill off suppresses inline prediction and autocorrect.
        let noAutofill = NveTextInputHints.resolve(NveTextInputHintInput(autofill: .off))
        XCTAssertTrue(noAutofill.suppressInlinePrediction)
        XCTAssertEqual(noAutofill.autocorrect, .no)

        // Name autofill capitalizes words unless secure.
        let nameResolved = NveTextInputHints.resolve(NveTextInputHintInput(autofill: .name))
        XCTAssertEqual(nameResolved.autocap, .words)
        XCTAssertEqual(nameResolved.autocorrect, .default)
        let secureName = NveTextInputHints.resolve(NveTextInputHintInput(autofill: .name, secure: true))
        XCTAssertEqual(secureName.autocap, .none)

        // Grapheme-aware maxLength replacement guard (emoji counts as 1 grapheme).
        XCTAssertTrue(NveTextInputHints.shouldAllowReplacement(
            current: "ab", range: NSRange(location: 2, length: 0), replacement: "👍", maxLength: 3, hasMarkedText: false
        ))
        XCTAssertFalse(NveTextInputHints.shouldAllowReplacement(
            current: "ab👍", range: NSRange(location: 4, length: 0), replacement: "x", maxLength: 3, hasMarkedText: false
        ))
        XCTAssertTrue(NveTextInputHints.shouldAllowReplacement(
            current: "ab👍", range: NSRange(location: 4, length: 0), replacement: "x", maxLength: 3, hasMarkedText: true
        ))
        // Negative / NSNotFound NSRange guards must never trap in NSString.replacingCharacters.
        XCTAssertTrue(NveTextInputHints.shouldAllowReplacement(
            current: "abc", range: NSRange(location: -1, length: 0), replacement: "x", maxLength: 3, hasMarkedText: false
        ))
        XCTAssertTrue(NveTextInputHints.shouldAllowReplacement(
            current: "abc", range: NSRange(location: 0, length: -1), replacement: "x", maxLength: 3, hasMarkedText: false
        ))
        XCTAssertTrue(NveTextInputHints.shouldAllowReplacement(
            current: "abc", range: NSRange(location: NSNotFound, length: 0), replacement: "x", maxLength: 3, hasMarkedText: false
        ))

        #if os(macOS)
        XCTAssertNil(NveTextInputHints.macContentType(for: nil))
        XCTAssertNil(NveTextInputHints.macContentType(for: .off))
        XCTAssertEqual(NveTextInputHints.macContentType(for: .username), .username)
        XCTAssertEqual(NveTextInputHints.macContentType(for: .currentPassword), .password)
        XCTAssertEqual(NveTextInputHints.macContentType(for: .oneTimeCode), .oneTimeCode)
        if #available(macOS 14.0, *) {
            XCTAssertEqual(NveTextInputHints.macContentType(for: .email), .emailAddress)
            XCTAssertEqual(NveTextInputHints.macContentType(for: .ccNumber), .creditCardNumber)
            XCTAssertEqual(NveTextInputHints.macContentType(for: .ccCsc), .creditCardSecurityCode)
        }
        #endif
    }

    func testControlledTextSyncAsyncValueGenAndIme() {
        let state = NveControlledTextState()
        XCTAssertTrue(state.shouldApplyAppValue("hello", valueGen: 0, currentShownText: "", hasMarkedText: false))
        XCTAssertFalse(state.shouldApplyAppValue("hello", valueGen: 0, currentShownText: "hello", hasMarkedText: false))

        // Sync edit + reject write-back via processNativeEdit.
        var shown = "hello"
        var dispatched: [NveTextInputAction] = []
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

        // EventBatchBuilder wire push routes through pushTableEventText with generated NveTextInputTables constants.
        var batch = EventBatchBuilder()
        let node = NodeId(index: 7, generation: 1)
        let actions: [NveTextInputAction] = [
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

            let expectedTextEvents: [(Int, NveTextInputTables.TextInput.Event, String)] = [
                (1, .change, "ok"),
                (2, .submit, "ok"),
                (3, .compositionStart, "n"),
                (4, .compositionUpdate, "ni"),
                (5, .compositionEnd, "漢"),
            ]
            for (idx, ev, text) in expectedTextEvents {
                let rec = reader.record(at: idx)!
                XCTAssertEqual(rec.table, NveTextInputTables.TextInput.key)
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
        XCTAssertEqual(NveTextInputAction.textChange("ok").textInputEvent, .change)
        XCTAssertEqual(NveTextInputAction.submit("ok").textInputEvent, .submit)
        XCTAssertEqual(NveTextInputAction.compositionEnd("漢").textInputEvent, .compositionEnd)
        XCTAssertNil(NveTextInputAction.focus.textInputEvent)
    }

    func testDeferredFlushMaxLengthCompositionAndRaces() {
        // 1. Deferred flush branch in processNativeEdit: app publishes a deferred value during
        //    composition, then composition cancels back to `dispatched` (no `.textChange`), so
        //    `pendingAppValue` flushes immediately into `writeText`.
        let deferredState = NveControlledTextState()
        XCTAssertTrue(deferredState.shouldApplyAppValue("base", valueGen: 0, currentShownText: "", hasMarkedText: false))
        XCTAssertEqual(
            deferredState.handleUserEdit(newText: "basea", hasMarkedText: true, markedText: "a"),
            [.compositionStart("a")]
        )
        XCTAssertFalse(deferredState.shouldApplyAppValue("server_reset", valueGen: 1, currentShownText: "basea", hasMarkedText: true))
        var flushed = "base"
        var dispatched: [NveTextInputAction] = []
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
        let genState = NveControlledTextState()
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
        let maxState = NveControlledTextState()
        XCTAssertTrue(maxState.shouldApplyAppValue("", valueGen: 0, currentShownText: "", hasMarkedText: false))
        var truncatedShown = "abcdef"
        var maxDispatched: [NveTextInputAction] = []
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
        let compState = NveControlledTextState()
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

        // 5. `A -> B -> A` echo race + lagging echo with bumped valueGen.
        let raceState = NveControlledTextState()
        XCTAssertTrue(raceState.shouldApplyAppValue("A", valueGen: 0, currentShownText: "", hasMarkedText: false))
        XCTAssertEqual(raceState.handleUserEdit(newText: "B", hasMarkedText: false, markedText: nil), [.textChange("B")])
        XCTAssertEqual(raceState.handleUserEdit(newText: "A", hasMarkedText: false, markedText: nil), [.textChange("A")])
        XCTAssertFalse(raceState.shouldApplyAppValue("A", valueGen: 0, currentShownText: "A", hasMarkedText: false))
        XCTAssertFalse(raceState.shouldApplyAppValue("B", valueGen: 1, currentShownText: "A", hasMarkedText: false))
        XCTAssertFalse(raceState.shouldApplyAppValue("A", valueGen: 2, currentShownText: "A", hasMarkedText: false))
        XCTAssertTrue(raceState.shouldApplyAppValue("C", valueGen: 2, currentShownText: "A", hasMarkedText: false))
    }
}
