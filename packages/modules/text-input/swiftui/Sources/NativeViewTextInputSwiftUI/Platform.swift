import CoreGraphics
import CoreText
import Foundation
import NativeViewHost
import NativeViewSwiftUI
import NativeViewTextInputApple
import SwiftUI

#if os(macOS)
import AppKit
#endif

/// Platform-backed editable text input overlay (`NSTextField`/`NSTextView` on macOS,
/// `UITextField`/`UITextView` on iOS / visionOS) with IME guards and controlled-echo suppression
/// backed by `NativeViewTextInputApple.NvControlledTextState` and `NativeViewTextInputApple.NvTextInputHints`.
public struct NvPlatformTextInput: View {
    public let descriptor: NvTextInputDescriptor
    public let controller: NvSurfaceController

    public init(descriptor: NvTextInputDescriptor, controller: NvSurfaceController) {
        self.descriptor = descriptor
        self.controller = controller
    }

    public var body: some View {
        #if os(macOS)
        NvMacTextInputRepresentable(descriptor: descriptor, controller: controller)
        #elseif canImport(UIKit) && !os(watchOS) && !os(tvOS)
        NvUIKitTextInputRepresentable(descriptor: descriptor, controller: controller)
        #else
        NvFallbackTextInputView(descriptor: descriptor, controller: controller)
        #endif
    }
}

@MainActor
internal func dispatchTextInputActions(
    _ actions: [NvTextInputAction],
    nodeId: NodeId,
    controller: NvSurfaceController
) {
    guard !actions.isEmpty else { return }
    let sid = controller.surfaceId
    let ts = NvEvent.nowUs()
    controller.dispatchBatch { batch in
        for action in actions {
            action.push(into: &batch, surface: sid, node: nodeId, timestamp: ts)
        }
    }
}

// MARK: - macOS (`NSTextField` / `NSSecureTextField` / `NSTextView`)

#if os(macOS)

@MainActor
internal final class NvPlatformNSTextView: NSTextView {
    var onMarkedTextChanged: (() -> Void)?
    var placeholderString: String = "" { didSet { if oldValue != placeholderString { needsDisplay = true } } }
    var placeholderColor: NSColor = .placeholderTextColor
    internal private(set) var isInInsertText = false

    override func insertText(_ string: Any, replacementRange: NSRange) {
        // `super.insertText` calls `unmarkText()` and `textDidChange` BEFORE returning: suppress
        // intermediate callbacks so `.compositionEnd` + `.textChange` fire once after `textStorage`
        // and `NSLayoutManager` finish committing (avoiding re-entrant `tv.string` mutation).
        isInInsertText = true
        super.insertText(string, replacementRange: replacementRange)
        isInInsertText = false
        onMarkedTextChanged?()
    }

    override func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
        super.setMarkedText(string, selectedRange: selectedRange, replacementRange: replacementRange)
        if !isInInsertText { onMarkedTextChanged?() }
    }

    override func unmarkText() {
        super.unmarkText()
        if !isInInsertText { onMarkedTextChanged?() }
    }

    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        if string.isEmpty && !placeholderString.isEmpty {
            let attrs: [NSAttributedString.Key: Any] = [
                .font: font ?? NSFont.systemFont(ofSize: 16),
                .foregroundColor: placeholderColor,
            ]
            let inset = textContainerInset
            let pad = textContainer?.lineFragmentPadding ?? 5
            (placeholderString as NSString).draw(at: NSPoint(x: inset.width + pad, y: inset.height), withAttributes: attrs)
        }
    }
}

extension NvMacClippedOverlayHostView: NvClippedOverlayHostView {}

@MainActor
internal struct NvMacTextInputRepresentable: NSViewRepresentable, NvTextInputPlatformRepresentable {
    typealias PlatformCoordinator = Coordinator
    let descriptor: NvTextInputDescriptor
    let controller: NvSurfaceController

    func makeCoordinator() -> Coordinator {
        Coordinator(descriptor: descriptor, controller: controller)
    }

    func makeNSView(context: Context) -> NvMacClippedOverlayHostView {
        let content: NSView
        if descriptor.props.multiline {
            let scroll = NSScrollView(frame: .zero)
            scroll.drawsBackground = false
            scroll.borderType = .noBorder
            scroll.hasVerticalScroller = true
            scroll.autohidesScrollers = true
            let tv = NvPlatformNSTextView(frame: .zero)
            tv.drawsBackground = false
            tv.isRichText = false
            tv.allowsUndo = true
            tv.isVerticallyResizable = true
            tv.isHorizontallyResizable = false
            tv.autoresizingMask = [.width]
            tv.textContainer?.widthTracksTextView = true
            tv.textContainerInset = NSSize(width: 4, height: 4)
            tv.delegate = context.coordinator
            tv.onMarkedTextChanged = { [weak coord = context.coordinator, weak tv] in
                guard let coord, let tv else { return }
                coord.handleTextViewEdit(tv)
            }
            scroll.documentView = tv
            context.coordinator.textView = tv
            applyMultilineProps(to: tv, coordinator: context.coordinator)
            content = scroll
        } else {
            let field: NSTextField = descriptor.props.secure
                ? NvPlatformNSSecureTextField(frame: .zero) : NvPlatformNSTextField(frame: .zero)
            field.isBordered = false
            field.drawsBackground = false
            field.focusRingType = .none
            field.usesSingleLineMode = true
            field.lineBreakMode = .byClipping
            field.cell?.wraps = false
            field.cell?.isScrollable = true
            field.delegate = context.coordinator
            context.coordinator.textField = field
            applySingleLineProps(to: field, coordinator: context.coordinator)
            content = field
        }
        let host = NvMacClippedOverlayHostView(contentView: content)
        host.contentRect = descriptor.contentRectInClip
        return host
    }

    func updateNSView(_ nsView: NvMacClippedOverlayHostView, context: Context) {
        applyUpdate(to: nsView, coordinator: context.coordinator)
    }

    static func dismantleNSView(_ nsView: NvMacClippedOverlayHostView, coordinator: Coordinator) {
        coordinator.teardown()
    }

    func applySingleLineProps(to field: NSTextField, coordinator: Coordinator) {
        let props = descriptor.props
        let prev = coordinator.lastApplied
        if prev == nil || prev?.props.placeholder != props.placeholder {
            field.placeholderString = props.placeholder
        }
        if prev == nil || prev?.props.disabled != props.disabled || prev?.props.readOnly != props.readOnly {
            field.isEnabled = !props.disabled
            field.isEditable = !props.readOnly && !props.disabled
            field.isSelectable = !props.disabled
        }
        if prev == nil || prev?.props.hintInput != props.hintInput {
            NvTextInputHints.apply(props.hintInput, to: field)
        }
        if prev == nil || prev?.style != descriptor.style {
            field.font = nvMacFont(for: descriptor.style)
            field.textColor = nvMacColor(for: descriptor.style.color)
            field.alignment = NvSelectableTextBuilder.alignment(descriptor.style.align)
        }
        if prev == nil || prev?.accessibilityLabel != descriptor.accessibilityLabel ||
            prev?.accessibilityHint != descriptor.accessibilityHint
        {
            field.setAccessibilityLabel(descriptor.accessibilityLabel)
            field.setAccessibilityHelp(descriptor.accessibilityHint)
        }
        coordinator.lastApplied = descriptor

        let editor = field.currentEditor() as? NSTextView
        let hasMarked = editor.map { $0.hasMarkedText() || $0.markedRange().length > 0 } ?? false
        if !hasMarked && coordinator.state.isComposing {
            coordinator.state.deferAppValue(props.value, valueGen: props.valueGen)
            coordinator.scheduleSilentCompositionReconcile()
        } else if coordinator.state.shouldApplyAppValue(
            props.value, valueGen: props.valueGen, currentShownText: field.stringValue, hasMarkedText: hasMarked
        ) {
            coordinator.state.withHostWrite {
                Coordinator.writePreservingSelection(props.value, to: field, editor: editor)
            }
            coordinator.state.recordHostSelection(
                editor.flatMap { NvTextSelection.fromUtf16Range($0.selectedRange(), in: field.stringValue) }
            )
            coordinator.appliedSpans = nil
        }
        let spans = resolveEffectiveSpans(descriptor: descriptor, store: controller.store)
        coordinator.state.withHostWrite {
            nvApplyMacTextFieldSpans(
                field,
                editor: editor,
                style: descriptor.style,
                spans: spans,
                secure: props.secure,
                hasMarked: hasMarked,
                appliedState: &coordinator.appliedSpans
            )
        }
        coordinator.syncSelection(in: field, editor: editor, props: props, hasMarked: hasMarked)
        // The field editor may already be attached (focused before this update).
        if editor != nil { coordinator.fieldEditorDidAttach(field) }
    }

    func applyMultilineProps(to tv: NvPlatformNSTextView, coordinator: Coordinator) {
        let props = descriptor.props
        let prev = coordinator.lastApplied
        if prev == nil || prev?.props.disabled != props.disabled || prev?.props.readOnly != props.readOnly {
            tv.isEditable = !props.readOnly && !props.disabled
            tv.isSelectable = !props.disabled
        }
        if prev == nil || prev?.props.placeholder != props.placeholder {
            tv.placeholderString = props.placeholder
        }
        if prev == nil || prev?.style != descriptor.style {
            let fg = nvMacColor(for: descriptor.style.color)
            tv.font = nvMacFont(for: descriptor.style)
            tv.textColor = fg
            tv.insertionPointColor = fg
            tv.alignment = NvSelectableTextBuilder.alignment(descriptor.style.align)
            tv.placeholderColor = fg.withAlphaComponent(0.45)
        }
        if prev == nil || prev?.accessibilityLabel != descriptor.accessibilityLabel ||
            prev?.accessibilityHint != descriptor.accessibilityHint
        {
            tv.setAccessibilityLabel(descriptor.accessibilityLabel)
            tv.setAccessibilityHelp(descriptor.accessibilityHint)
        }
        coordinator.lastApplied = descriptor

        let hasMarked = tv.hasMarkedText() || tv.markedRange().length > 0
        if !hasMarked && coordinator.state.isComposing {
            coordinator.state.deferAppValue(props.value, valueGen: props.valueGen)
            coordinator.scheduleSilentCompositionReconcile()
        } else if coordinator.state.shouldApplyAppValue(
            props.value, valueGen: props.valueGen, currentShownText: tv.string, hasMarkedText: hasMarked
        ) {
            coordinator.state.withHostWrite {
                Coordinator.writePreservingSelection(props.value, to: tv)
            }
            coordinator.state.recordHostSelection(NvTextSelection.fromUtf16Range(tv.selectedRange(), in: tv.string))
            coordinator.appliedSpans = nil
        }
        let spans = resolveEffectiveSpans(descriptor: descriptor, store: controller.store)
        coordinator.state.withHostWrite {
            nvApplyMacTextViewSpans(
                tv,
                style: descriptor.style,
                spans: spans,
                hasMarked: hasMarked,
                appliedState: &coordinator.appliedSpans
            )
        }
        coordinator.syncSelection(in: tv, props: props, hasMarked: hasMarked)
    }

    @MainActor
    final class Coordinator: NSObject, NSTextFieldDelegate, NSTextViewDelegate, NvFieldEditorHooks,
        NvTextInputPlatformCoordinator
    {
        var descriptor: NvTextInputDescriptor
        var lastApplied: NvTextInputDescriptor?
        var appliedSpans: NvAppliedSpansState?
        let controller: NvSurfaceController
        let state = NvControlledTextState()
        weak var textField: NSTextField?
        weak var textView: NvPlatformNSTextView?
        private weak var observedFieldEditor: NSTextView?
        private var pendingSilentReconcile = false

        init(descriptor: NvTextInputDescriptor, controller: NvSurfaceController) {
            self.descriptor = descriptor
            self.controller = controller
        }

        deinit {
            NotificationCenter.default.removeObserver(self)
        }

        private func stopObservingFieldEditor() {
            if let editor = observedFieldEditor {
                NotificationCenter.default.removeObserver(
                    self, name: NSTextView.didChangeSelectionNotification, object: editor
                )
            } else {
                NotificationCenter.default.removeObserver(
                    self, name: NSTextView.didChangeSelectionNotification, object: nil
                )
            }
            observedFieldEditor = nil
        }

        private func startObservingFieldEditor(_ editor: NSTextView) {
            stopObservingFieldEditor()
            observedFieldEditor = editor
            NotificationCenter.default.addObserver(
                self,
                selector: #selector(fieldEditorDidChangeSelection(_:)),
                name: NSTextView.didChangeSelectionNotification,
                object: editor
            )
        }

        func teardown() {
            stopObservingFieldEditor()
            textField?.delegate = nil
            textView?.delegate = nil
            textView?.onMarkedTextChanged = nil
            let actions: [NvTextInputAction]
            if state.isFocused {
                actions = state.handleFocusChange(false)
            } else if state.isComposing {
                actions = state.reconcileEndedCompositionIfNeeded(currentText: state.dispatched, hasMarkedText: false)
            } else {
                actions = []
            }
            guard !actions.isEmpty else { return }
            let ctrl = controller
            let nid = descriptor.id
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    dispatchTextInputActions(actions, nodeId: nid, controller: ctrl)
                }
            }
        }

        func scheduleSilentCompositionReconcile() {
            guard !pendingSilentReconcile else { return }
            pendingSilentReconcile = true
            DispatchQueue.main.async { [weak self] in
                MainActor.assumeIsolated {
                    guard let self else { return }
                    self.pendingSilentReconcile = false
                    if let tv = self.textView {
                        self.handleTextViewEdit(tv)
                    } else if let field = self.textField {
                        self.handleTextFieldEdit(field, editor: field.currentEditor() as? NSTextView)
                    }
                }
            }
        }

        static func writePreservingSelection(_ text: String, to field: NSTextField, editor: NSTextView?) {
            let prevSel = editor?.selectedRange()
            field.stringValue = text
            if let editor, let sel = prevSel {
                editor.setSelectedRange(NvTextSelection.preservedUtf16Range(sel, in: text))
            }
        }

        static func writePreservingSelection(_ text: String, to tv: NSTextView) {
            let prevSel = tv.selectedRange()
            tv.string = text
            tv.setSelectedRange(NvTextSelection.preservedUtf16Range(prevSel, in: text))
        }

        static func writeSelection(_ selection: NvTextSelection, to editor: NSTextView) {
            let range = selection.toUtf16Range(in: editor.string)
            let utf16Len = (editor.string as NSString).length
            let loc = min(range.location, utf16Len)
            editor.setSelectedRange(NSRange(location: loc, length: min(range.length, utf16Len - loc)))
        }

        func syncSelection(in field: NSTextField, editor: NSTextView?, props: NvTextInputProps, hasMarked: Bool) {
            let req = NvTextSelection(anchor: props.selectionStart, focus: props.selectionEnd)
            guard let target = state.shouldApplyAppSelection(
                req, selectionGen: props.selectionGen, currentShownText: field.stringValue, hasMarkedText: hasMarked
            ) else { return }
            if let editor {
                state.withHostWrite { Self.writeSelection(target, to: editor) }
            } else {
                state.deferUnappliedSelection(target)
            }
        }

        func syncSelection(in tv: NSTextView, props: NvTextInputProps, hasMarked: Bool) {
            let req = NvTextSelection(anchor: props.selectionStart, focus: props.selectionEnd)
            guard let target = state.shouldApplyAppSelection(
                req, selectionGen: props.selectionGen, currentShownText: tv.string, hasMarkedText: hasMarked
            ) else { return }
            state.withHostWrite { Self.writeSelection(target, to: tv) }
        }

        private func emit(_ actions: [NvTextInputAction]) {
            dispatchTextInputActions(actions, nodeId: descriptor.id, controller: controller)
        }

        private func markedText(in tv: NSTextView?) -> (hasMarked: Bool, text: String?) {
            guard let tv else { return (false, nil) }
            let range = tv.markedRange()
            let hasMarked = tv.hasMarkedText() || range.length > 0
            guard hasMarked else { return (false, nil) }
            let ns = tv.string as NSString
            guard range.location != NSNotFound, range.location + range.length <= ns.length else {
                return (true, "")
            }
            return (true, ns.substring(with: range))
        }

        func reapplySpans(force: Bool = false) {
            if force { appliedSpans = nil }
            let spans = resolveEffectiveSpans(descriptor: descriptor, store: controller.store)
            if let tv = textView {
                let hasMarked = tv.hasMarkedText() || tv.markedRange().length > 0
                state.withHostWrite {
                    nvApplyMacTextViewSpans(
                        tv,
                        style: descriptor.style,
                        spans: spans,
                        hasMarked: hasMarked,
                        appliedState: &appliedSpans
                    )
                }
            } else if let field = textField {
                let editor = field.currentEditor() as? NSTextView
                let hasMarked = editor.map { $0.hasMarkedText() || $0.markedRange().length > 0 } ?? false
                state.withHostWrite {
                    nvApplyMacTextFieldSpans(
                        field,
                        editor: editor,
                        style: descriptor.style,
                        spans: spans,
                        secure: descriptor.props.secure,
                        hasMarked: hasMarked,
                        appliedState: &appliedSpans
                    )
                }
            }
        }

        /// Focus (click, Tab, `makeFirstResponder`, read-only selection) attached the field editor:
        /// observes it, emits focus, and applies a deferred controlled selection or reports the live one.
        func fieldEditorDidAttach(_ field: NSTextField) {
            guard let editor = field.currentEditor() as? NSTextView, editor !== observedFieldEditor else { return }
            startObservingFieldEditor(editor)
            emit(state.handleFocusChange(true))
            let hasMarked = markedText(in: editor).hasMarked
            if let pending = state.takePendingSelection(currentShownText: editor.string, hasMarkedText: hasMarked) {
                state.withHostWrite { Self.writeSelection(pending, to: editor) }
            } else if let sel = NvTextSelection.fromUtf16Range(editor.selectedRange(), in: editor.string) {
                emit(state.handleUserSelectionChange(
                    sel, hasMarkedText: hasMarked, listensSelectionChange: descriptor.props.listensSelectionChange
                ))
            }
        }

        func fieldEditorDidDetach(_ field: NSTextField) {
            stopObservingFieldEditor()
            emit(state.handleFocusChange(false))
            // The cell draws its own value again; re-apply styled spans onto `attributedStringValue` (#10, #14b).
            reapplySpans(force: true)
        }

        @objc func fieldEditorDidChangeSelection(_ notification: Notification) {
            // The window's field editor is shared by every field: only report it while attached to ours.
            guard let editor = notification.object as? NSTextView,
                  let field = textField,
                  editor === observedFieldEditor,
                  (field.currentEditor() as? NSTextView) === editor,
                  !state.isWritingFromHost
            else { return }
            let marked = markedText(in: editor)
            guard !marked.hasMarked else { return }
            if state.isComposing {
                handleTextFieldEdit(field, editor: editor)
                return
            }
            guard let sel = NvTextSelection.fromUtf16Range(editor.selectedRange(), in: editor.string) else { return }
            emit(state.handleUserSelectionChange(
                sel, hasMarkedText: false, listensSelectionChange: descriptor.props.listensSelectionChange
            ))
        }

        func controlTextDidChange(_ obj: Notification) {
            guard let field = obj.object as? NSTextField else { return }
            let editor = (obj.userInfo?["NSFieldEditor"] as? NSTextView) ?? (field.currentEditor() as? NSTextView)
            handleTextFieldEdit(field, editor: editor)
        }

        func handleTextFieldEdit(_ field: NSTextField, editor: NSTextView?) {
            let wasComposing = state.isComposing
            let marked = markedText(in: editor)
            state.processNativeEdit(
                currentText: field.stringValue,
                hasMarkedText: marked.hasMarked,
                markedText: marked.text,
                maxLength: descriptor.props.maxLength,
                isSynchronous: controller.dispatchesSynchronously,
                dispatch: emit,
                readAppValue: { controller.store.textInputValue(for: descriptor.id) },
                readValueGen: { self.controller.store.textInputValueGen(for: self.descriptor.id) },
                currentSelection: {
                    guard let ed = editor ?? (field.currentEditor() as? NSTextView) else { return nil }
                    return NvTextSelection.fromUtf16Range(ed.selectedRange(), in: field.stringValue)
                },
                readSelection: { self.controller.store.textInputSelection(for: self.descriptor.id) },
                writeText: { Self.writePreservingSelection($0, to: field, editor: editor) },
                writeSelection: { sel in
                    guard let ed = editor ?? (field.currentEditor() as? NSTextView) else { return false }
                    Self.writeSelection(sel, to: ed)
                    return true
                }
            )
            if wasComposing && !marked.hasMarked {
                reapplySpans(force: true)
            }
        }

        func control(_ control: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
            guard commandSelector == #selector(NSResponder.insertNewline(_:)),
                  let field = control as? NSTextField,
                  !descriptor.props.readOnly, !descriptor.props.disabled
            else { return false }
            let marked = markedText(in: textView)
            let sel = !marked.hasMarked ? NvTextSelection.fromUtf16Range(textView.selectedRange(), in: field.stringValue) : nil
            let actions = state.handleSubmitActions(
                currentText: field.stringValue, hasMarkedText: marked.hasMarked, selection: sel
            )
            guard !actions.isEmpty else { return false }
            emit(actions)
            return true
        }

        func textDidBeginEditing(_ notification: Notification) {
            emit(state.handleFocusChange(true))
            if let tv = notification.object as? NSTextView ?? textView {
                let hasMarked = markedText(in: tv).hasMarked
                if let pending = state.takePendingSelection(currentShownText: tv.string, hasMarkedText: hasMarked) {
                    state.withHostWrite { Self.writeSelection(pending, to: tv) }
                }
            }
        }

        func textDidEndEditing(_ notification: Notification) {
            let wasComposing = state.isComposing
            emit(state.handleFocusChange(false))
            if wasComposing {
                reapplySpans(force: true)
            }
        }

        func textDidChange(_ notification: Notification) {
            guard let tv = notification.object as? NSTextView else { return }
            if let ptv = tv as? NvPlatformNSTextView, ptv.isInInsertText { return }
            handleTextViewEdit(tv)
        }

        func textViewDidChangeSelection(_ notification: Notification) {
            guard let tv = notification.object as? NSTextView else { return }
            if let ptv = tv as? NvPlatformNSTextView, ptv.isInInsertText { return }
            guard !state.isWritingFromHost else { return }
            let marked = markedText(in: tv)
            guard !marked.hasMarked else { return }
            if state.isComposing {
                handleTextViewEdit(tv)
                return
            }
            guard let sel = NvTextSelection.fromUtf16Range(tv.selectedRange(), in: tv.string) else { return }
            emit(state.handleUserSelectionChange(
                sel, hasMarkedText: false, listensSelectionChange: descriptor.props.listensSelectionChange
            ))
        }

        func handleTextViewEdit(_ tv: NSTextView) {
            let wasComposing = state.isComposing
            let marked = markedText(in: tv)
            state.processNativeEdit(
                currentText: tv.string,
                hasMarkedText: marked.hasMarked,
                markedText: marked.text,
                maxLength: descriptor.props.maxLength,
                isSynchronous: controller.dispatchesSynchronously,
                dispatch: emit,
                readAppValue: { controller.store.textInputValue(for: descriptor.id) },
                readValueGen: { self.controller.store.textInputValueGen(for: self.descriptor.id) },
                currentSelection: { NvTextSelection.fromUtf16Range(tv.selectedRange(), in: tv.string) },
                readSelection: { self.controller.store.textInputSelection(for: self.descriptor.id) },
                writeText: { Self.writePreservingSelection($0, to: tv) },
                writeSelection: { sel in
                    Self.writeSelection(sel, to: tv)
                    return true
                }
            )
            if wasComposing && !marked.hasMarked {
                reapplySpans(force: true)
            }
        }
    }
}

#endif
