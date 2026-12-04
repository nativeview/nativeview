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
        XCTAssertEqual(NveTextInputTables.TextInput.valueGen.word, 12)
        XCTAssertEqual(NveTextInputTables.TextInput.valueGen.bits, 32)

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

        // EventBatchBuilder wire push uses generated discriminants cleanly.
        var batch = EventBatchBuilder()
        let node = NodeId(index: 7, generation: 1)
        NveTextInputAction.textChange("ok").push(into: &batch, surface: 1, node: node, timestamp: 100)
        NveTextInputAction.submit("ok").push(into: &batch, surface: 1, node: node, timestamp: 101)
        NveTextInputAction.compositionEnd("漢").push(into: &batch, surface: 1, node: node, timestamp: 102)
        XCTAssertEqual(batch.count, 3)
        XCTAssertEqual(NveTextInputAction.textChange("ok").textInputEvent, .change)
        XCTAssertEqual(NveTextInputAction.submit("ok").textInputEvent, .submit)
        XCTAssertEqual(NveTextInputAction.compositionEnd("漢").textInputEvent, .compositionEnd)
        XCTAssertNil(NveTextInputAction.focus.textInputEvent)
    }
}
