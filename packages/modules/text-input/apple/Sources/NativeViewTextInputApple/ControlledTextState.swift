import Foundation
import NativeViewHost

/// Outbound NV action emitted by ``NvControlledTextState``.
public enum NvTextInputAction: Equatable, Sendable {
    case focus
    case blur
    case compositionStart(String)
    case compositionUpdate(String)
    case compositionEnd(String)
    case textChange(String, selection: NvTextSelection? = nil)
    case submit(String)
    case selectionChange(NvTextSelection)

    /// Generated `nv.text_input` event discriminant for text-input table events (`nil` for
    /// interaction-table `.focus`/`.blur` actions).
    public var textInputEvent: NvTextInputTables.TextInput.Event? {
        switch self {
        case .focus, .blur: return nil
        case .textChange: return .change
        case .submit: return .submit
        case .compositionStart: return .compositionStart
        case .compositionUpdate: return .compositionUpdate
        case .compositionEnd: return .compositionEnd
        case .selectionChange: return .selectionChange
        }
    }

    /// Appends this action as a wire-ready event into `batch`, routing `nv.text_input` actions
    /// through `EventBatchBuilder.pushTableEventText` / `pushTableEvent` with generated
    /// `NvTextInputTables` constants.
    public func push(into batch: inout EventBatchBuilder, surface: UInt32, node: NodeId, timestamp: UInt64) {
        switch self {
        case .focus:
            batch.pushFocus(surface: surface, node: node.raw, timestamp: timestamp)
        case .blur:
            batch.pushBlur(surface: surface, node: node.raw, timestamp: timestamp)
        case let .textChange(text, selection):
            if let sel = selection {
                batch.pushTableEventText(
                    table: NvTextInputTables.TextInput.key,
                    surface: surface,
                    node: node.raw,
                    timestamp: timestamp,
                    event: NvTextInputTables.TextInput.Event.change.rawValue,
                    p0: sel.anchor,
                    p1: sel.focus,
                    p2: nvTextInputEventSelectionPresent,
                    text: text
                )
            } else {
                batch.pushTableEventText(
                    table: NvTextInputTables.TextInput.key,
                    surface: surface,
                    node: node.raw,
                    timestamp: timestamp,
                    event: NvTextInputTables.TextInput.Event.change.rawValue,
                    text: text
                )
            }
        case let .selectionChange(sel):
            batch.pushTableEvent(
                table: NvTextInputTables.TextInput.key,
                surface: surface,
                node: node.raw,
                timestamp: timestamp,
                event: NvTextInputTables.TextInput.Event.selectionChange.rawValue,
                p0: sel.anchor,
                p1: sel.focus,
                p2: nvTextInputEventSelectionPresent
            )
        case let .submit(text),
             let .compositionStart(text),
             let .compositionUpdate(text),
             let .compositionEnd(text):
            if let ev = textInputEvent {
                batch.pushTableEventText(
                    table: NvTextInputTables.TextInput.key,
                    surface: surface,
                    node: node.raw,
                    timestamp: timestamp,
                    event: ev.rawValue,
                    text: text
                )
            }
        }
    }
}

/// Platform-agnostic controlled-text + IME composition state machine shared across AppKit, UIKit,
/// and SwiftUI `nv.text_input` leaves:
/// - Never clobbers active CJK / dead-key marked-text preedit during app re-renders.
/// - Suppresses echoes of in-flight user edits (32-entry FIFO) so async / paired responses never
///   fight the user's caret or newer typing.
/// - Supports `nv.text_input.value_gen` generation bumps to force explicit app-side value resets
///   even when the published string matches the prior `appValue`.
/// - Emits balanced `CompositionStart` / `CompositionUpdate` / `CompositionEnd` transitions,
///   suppresses `Change` and `Submit` during active composition, and closes active composition
///   cleanly on blur.
public final class NvControlledTextState {
    public static let maxInFlight = NvTextInputControlledPolicy.textInputMaxInFlight

    public private(set) var appValue: String = ""
    public private(set) var dispatched: String = ""
    public private(set) var lastValueGen: UInt32 = 0
    public private(set) var lastSelectionGen: UInt32 = 0
    public private(set) var lastSelection: NvTextSelection?
    public private(set) var isSynced = false
    public private(set) var isWritingFromHost = false
    public private(set) var isComposing = false
    public private(set) var compositionText: String = ""
    public private(set) var isFocused = false

    private var inFlight: [String] = []
    private var preCompositionText: String = ""
    private var pendingAppValue: String?
    private var pendingValueGen: UInt32?
    private var pendingSelection: NvTextSelection?
    private var pendingSelectionGen: UInt32?
    /// A synchronous `.textChange` dispatch is in flight: controlled selections published during
    /// it wait (as pending) until the verdict text is final.
    private var isAwaitingVerdict = false

    public init() {}

    /// Runs `body` while host programmatic text writes are ignored by user-edit callbacks.
    public func withHostWrite<R>(_ body: () -> R) -> R {
        let prev = isWritingFromHost
        isWritingFromHost = true
        defer { isWritingFromHost = prev }
        return body()
    }

    /// Records `value` as pending until a deferred IME reconciliation runs.
    public func deferAppValue(_ value: String, valueGen: UInt32? = nil) {
        pendingAppValue = value
        pendingValueGen = valueGen
    }

    /// Reconciles an IME composition that ended natively without firing a text-change callback.
    public func reconcileEndedCompositionIfNeeded(
        currentText: String,
        hasMarkedText: Bool,
        selection: NvTextSelection? = nil
    ) -> [NvTextInputAction] {
        guard !hasMarkedText && isComposing else { return [] }
        return handleUserEdit(newText: currentText, hasMarkedText: false, markedText: nil, selection: selection)
    }

    /// Decides whether a controlled `selection_gen` update should be applied to the native control.
    ///
    /// Returns the clamped ``NvTextSelection`` to apply when `selectionGen` advances to a new
    /// non-zero value while not composing IME; returns `nil` when host-owned (`0`), unchanged,
    /// or deferred (unclamped) during active IME composition or a synchronous edit verdict.
    public func shouldApplyAppSelection(
        _ selection: NvTextSelection,
        selectionGen: UInt32,
        currentShownText: String,
        hasMarkedText: Bool
    ) -> NvTextSelection? {
        if selectionGen == 0 {
            lastSelectionGen = 0
            pendingSelection = nil
            pendingSelectionGen = nil
            return nil
        }
        if selectionGen == lastSelectionGen {
            if pendingSelectionGen != nil {
                pendingSelection = nil
                pendingSelectionGen = nil
            }
            return nil
        }
        if hasMarkedText || isComposing || isAwaitingVerdict {
            pendingSelection = selection
            pendingSelectionGen = selectionGen
            return nil
        }
        lastSelectionGen = selectionGen
        pendingSelection = nil
        pendingSelectionGen = nil
        let clamped = selection.clamped(in: currentShownText)
        lastSelection = clamped.ordered
        return clamped
    }

    /// Remembers a controlled selection that could not yet be written (e.g. an unfocused
    /// `NSTextField` with no field editor) so it applies when editing begins.
    public func deferUnappliedSelection(_ selection: NvTextSelection) {
        pendingSelection = selection
    }

    /// Consumes and clamps any pending controlled selection once editing begins or IME ends.
    public func takePendingSelection(currentShownText: String, hasMarkedText: Bool) -> NvTextSelection? {
        guard !hasMarkedText, !isComposing, let raw = pendingSelection else { return nil }
        if let gen = pendingSelectionGen {
            pendingSelection = nil
            pendingSelectionGen = nil
            return shouldApplyAppSelection(raw, selectionGen: gen, currentShownText: currentShownText, hasMarkedText: false)
        }
        pendingSelection = nil
        let clamped = raw.clamped(in: currentShownText)
        lastSelection = clamped.ordered
        return clamped
    }

    /// Re-reads the native caret after a host text write as the echo baseline (`nil` when the
    /// control has no readable selection), so a later user move back to the pre-write offset is
    /// not swallowed as an echo.
    public func recordHostSelection(_ selection: NvTextSelection?) {
        lastSelection = selection?.ordered
    }

    /// Processes a native selection change notification, suppressing host-write echoes, IME
    /// composition, and duplicate ranges; emits `.selectionChange` only when `listensSelectionChange`.
    public func handleUserSelectionChange(
        _ selection: NvTextSelection,
        hasMarkedText: Bool,
        listensSelectionChange: Bool
    ) -> [NvTextInputAction] {
        guard !isWritingFromHost, !hasMarkedText, !isComposing else { return [] }
        pendingSelection = nil
        if lastSelection == selection {
            return []
        }
        lastSelection = selection
        return listensSelectionChange ? [.selectionChange(selection)] : []
    }

    /// Decides whether the native control should overwrite its displayed text with `value`.
    public func shouldApplyAppValue(
        _ value: String,
        currentShownText: String,
        hasMarkedText: Bool
    ) -> Bool {
        shouldApplyAppValue(value, valueGen: lastValueGen, currentShownText: currentShownText, hasMarkedText: hasMarkedText)
    }

    /// Generation-aware publish sync using an explicit app-reset generation (`valueGen`).
    ///
    /// `valueGen` is strictly an explicit application reset generation (unsigned 32-bit,
    /// wrapping). Any change to `valueGen` after the initial sync unconditionally resets the
    /// field to `value`, clears `inFlight`, and returns `true` whenever `value != currentShownText`
    /// — even when `value` matches a previous locally emitted edit or the previous `appValue`.
    /// Same-generation publishes absorb delayed in-flight echoes without clobbering newer typing.
    public func shouldApplyAppValue(
        _ value: String,
        valueGen: UInt32,
        currentShownText: String,
        hasMarkedText: Bool
    ) -> Bool {
        if hasMarkedText {
            pendingAppValue = value
            pendingValueGen = valueGen
            return false
        }
        if isComposing {
            isComposing = false
            compositionText = ""
            preCompositionText = ""
        }
        pendingAppValue = nil
        pendingValueGen = nil

        if isSynced && valueGen != lastValueGen {
            lastValueGen = valueGen
            dispatched = value
            inFlight.removeAll(keepingCapacity: true)
            appValue = value
            return value != currentShownText
        }
        lastValueGen = valueGen

        if isSynced && value == appValue {
            return false
        }
        var shouldWrite = false
        if let echoIndex = inFlight.firstIndex(of: value) {
            inFlight.removeFirst(echoIndex + 1)
        } else if !isSynced || value != currentShownText {
            dispatched = value
            inFlight.removeAll(keepingCapacity: true)
            shouldWrite = true
        }
        appValue = value
        isSynced = true
        return shouldWrite
    }

    /// Processes a native text-change or marked-text update and returns ordered NV actions.
    public func handleUserEdit(
        newText: String,
        hasMarkedText: Bool,
        markedText: String?,
        selection: NvTextSelection? = nil
    ) -> [NvTextInputAction] {
        guard !isWritingFromHost else { return [] }

        if hasMarkedText {
            let preedit = markedText ?? ""
            if !isComposing {
                isComposing = true
                preCompositionText = dispatched
                compositionText = preedit
                return [.compositionStart(preedit)]
            }
            if preedit != compositionText {
                compositionText = preedit
                return [.compositionUpdate(preedit)]
            }
            return []
        }

        var actions: [NvTextInputAction] = []
        if isComposing {
            isComposing = false
            let committed = committedSegment(from: preCompositionText, to: newText)
            compositionText = ""
            preCompositionText = ""
            actions.append(.compositionEnd(committed))
        }
        if newText != dispatched {
            dispatched = newText
            pendingAppValue = nil
            pendingValueGen = nil
            if let gen = pendingSelectionGen {
                lastSelectionGen = gen
                pendingSelectionGen = nil
            }
            pendingSelection = nil
            if inFlight.count >= Self.maxInFlight { inFlight.removeFirst() }
            inFlight.append(newText)
            let clampedSel = selection?.clamped(in: newText)
            if let clampedSel {
                lastSelection = clampedSel.ordered
            }
            actions.append(.textChange(newText, selection: clampedSel))
        }
        return actions
    }

    /// Shared edit-reconciliation path across AppKit / UIKit coordinators.
    public func processNativeEdit(
        currentText: String,
        hasMarkedText: Bool,
        markedText: String?,
        maxLength: Int,
        isSynchronous: Bool,
        dispatch: ([NvTextInputAction]) -> Void,
        readAppValue: () -> String?,
        readValueGen: (() -> UInt32?)? = nil,
        currentSelection: (() -> NvTextSelection?)? = nil,
        readSelection: (() -> (selection: NvTextSelection, selectionGen: UInt32)?)? = nil,
        writeText: (String) -> Void,
        writeSelection: ((NvTextSelection) -> Bool)? = nil
    ) {
        guard !isWritingFromHost else { return }
        var current = currentText
        if !hasMarkedText, maxLength > 0, current.count > maxLength {
            current = String(current.prefix(maxLength))
            withHostWrite { writeText(current) }
        }
        let liveSel = !hasMarkedText ? currentSelection?() : nil
        let actions = handleUserEdit(
            newText: current, hasMarkedText: hasMarkedText, markedText: markedText, selection: liveSel
        )
        let emittedTextChange = actions.contains {
            if case .textChange = $0 { return true }
            return false
        }
        let awaitVerdict = isSynchronous && emittedTextChange && !hasMarkedText
        if !actions.isEmpty {
            isAwaitingVerdict = awaitVerdict
            dispatch(actions)
            isAwaitingVerdict = false
        }
        if awaitVerdict {
            var finalText = current
            if let answer = readAppValue() {
                if let writeBack = reconcileSynchronousAnswer(
                    appValue: answer,
                    valueGen: readValueGen?(),
                    hasMarkedText: false
                ) {
                    finalText = writeBack
                    withHostWrite { writeText(writeBack) }
                    recordHostSelection(currentSelection?())
                }
                if let selInfo = readSelection?(),
                   let target = shouldApplyAppSelection(
                       selInfo.selection,
                       selectionGen: selInfo.selectionGen,
                       currentShownText: finalText,
                       hasMarkedText: false
                   )
                {
                    apply(target, writeSelection)
                }
            }
            flushPendingSelection(finalText: finalText, writeSelection)
            return
        }
        if !hasMarkedText, !emittedTextChange {
            var finalText = current
            if let deferred = pendingAppValue {
                let deferredGen = pendingValueGen ?? lastValueGen
                pendingAppValue = nil
                pendingValueGen = nil
                if shouldApplyAppValue(deferred, valueGen: deferredGen, currentShownText: current, hasMarkedText: false) {
                    finalText = deferred
                    withHostWrite { writeText(deferred) }
                    recordHostSelection(currentSelection?())
                }
            }
            flushPendingSelection(finalText: finalText, writeSelection)
        }
    }

    /// Applies a deferred controlled `selection_gen` against `finalText` once the edit settled.
    private func flushPendingSelection(finalText: String, _ writeSelection: ((NvTextSelection) -> Bool)?) {
        guard pendingSelectionGen != nil,
              let target = takePendingSelection(currentShownText: finalText, hasMarkedText: false)
        else { return }
        apply(target, writeSelection)
    }

    private func apply(_ target: NvTextSelection, _ writeSelection: ((NvTextSelection) -> Bool)?) {
        guard let writeSelection else { return }
        let applied = withHostWrite { writeSelection(target) }
        if !applied { deferUnappliedSelection(target) }
    }

    /// Reconciles a synchronous app's post-dispatch value (and optional explicit reset `valueGen`):
    /// returns the value to write back when the app transformed or rejected the edit, else `nil`.
    public func reconcileSynchronousAnswer(
        appValue answer: String,
        valueGen: UInt32? = nil,
        hasMarkedText: Bool
    ) -> String? {
        if hasMarkedText || isComposing {
            pendingAppValue = answer
            pendingValueGen = valueGen
            return nil
        }
        pendingAppValue = nil
        pendingValueGen = nil
        if let valueGen {
            lastValueGen = valueGen
        }
        isSynced = true
        inFlight.removeAll(keepingCapacity: true)
        appValue = answer
        if answer != dispatched {
            dispatched = answer
            return answer
        }
        return nil
    }

    /// Emits `.submit` only when native IME has no marked text.
    public func handleSubmit(currentText: String, hasMarkedText: Bool) -> NvTextInputAction? {
        guard !hasMarkedText else { return nil }
        if isComposing {
            isComposing = false
            compositionText = ""
            preCompositionText = ""
        }
        return .submit(currentText)
    }

    /// Full action sequence for Return/Submit: reconciles any silently ended composition first.
    public func handleSubmitActions(
        currentText: String,
        hasMarkedText: Bool,
        selection: NvTextSelection? = nil
    ) -> [NvTextInputAction] {
        guard !hasMarkedText else { return [] }
        var actions = reconcileEndedCompositionIfNeeded(
            currentText: currentText, hasMarkedText: false, selection: selection
        )
        actions.append(.submit(currentText))
        return actions
    }

    /// Emits `.focus` / `.blur` only on state transitions; closes active composition on blur.
    public func handleFocusChange(_ focused: Bool) -> [NvTextInputAction] {
        guard focused != isFocused else { return [] }
        isFocused = focused
        if focused {
            return [.focus]
        }
        var actions: [NvTextInputAction] = []
        if isComposing {
            isComposing = false
            compositionText = ""
            preCompositionText = ""
            actions.append(.compositionEnd(""))
        }
        actions.append(.blur)
        return actions
    }

    private func committedSegment(from before: String, to after: String) -> String {
        guard after != before else { return "" }
        let a = Array(before)
        let b = Array(after)
        var prefix = 0
        while prefix < a.count && prefix < b.count && a[prefix] == b[prefix] { prefix += 1 }
        var suffix = 0
        while suffix < (a.count - prefix) && suffix < (b.count - prefix)
            && a[a.count - 1 - suffix] == b[b.count - 1 - suffix]
        {
            suffix += 1
        }
        let end = b.count - suffix
        return end > prefix ? String(b[prefix..<end]) : ""
    }
}
