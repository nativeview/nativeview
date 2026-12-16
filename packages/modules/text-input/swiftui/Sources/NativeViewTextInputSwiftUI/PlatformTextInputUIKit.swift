import CoreGraphics
import CoreText
import Foundation
import NativeViewHost
import NativeViewSwiftUI
import NativeViewTextInputApple
import SwiftUI

#if canImport(UIKit) && !os(watchOS) && !os(tvOS)
import UIKit

extension NvUIKitClippedOverlayHostView: NvClippedOverlayHostView {}

@MainActor
internal struct NvUIKitTextInputRepresentable: UIViewRepresentable, NvTextInputPlatformRepresentable {
    typealias PlatformCoordinator = Coordinator
    let descriptor: NvTextInputDescriptor
    let controller: NvSurfaceController

    func makeCoordinator() -> Coordinator {
        Coordinator(descriptor: descriptor, controller: controller)
    }

    func makeUIView(context: Context) -> NvUIKitClippedOverlayHostView {
        let content: UIView
        if descriptor.props.multiline {
            let tv = UITextView(frame: .zero)
            tv.backgroundColor = .clear
            tv.delegate = context.coordinator
            let placeholder = UILabel()
            placeholder.numberOfLines = 0
            placeholder.isUserInteractionEnabled = false
            placeholder.translatesAutoresizingMaskIntoConstraints = false
            tv.addSubview(placeholder)
            NSLayoutConstraint.activate([
                placeholder.topAnchor.constraint(equalTo: tv.topAnchor, constant: 8),
                placeholder.leadingAnchor.constraint(equalTo: tv.leadingAnchor, constant: 5),
                placeholder.trailingAnchor.constraint(lessThanOrEqualTo: tv.frameLayoutGuide.trailingAnchor, constant: -5),
            ])
            context.coordinator.textView = tv
            context.coordinator.placeholderLabel = placeholder
            applyMultilineProps(to: tv, coordinator: context.coordinator)
            content = tv
        } else {
            let field = UITextField(frame: .zero)
            field.backgroundColor = .clear
            field.borderStyle = .none
            field.delegate = context.coordinator
            field.addTarget(
                context.coordinator,
                action: #selector(Coordinator.onTextFieldEditingChanged(_:)),
                for: .editingChanged
            )
            context.coordinator.textField = field
            applySingleLineProps(to: field, coordinator: context.coordinator)
            content = field
        }
        let host = NvUIKitClippedOverlayHostView(contentView: content)
        host.contentRect = descriptor.contentRectInClip
        return host
    }

    func updateUIView(_ uiView: NvUIKitClippedOverlayHostView, context: Context) {
        applyUpdate(to: uiView, coordinator: context.coordinator)
    }

    static func dismantleUIView(_ uiView: NvUIKitClippedOverlayHostView, coordinator: Coordinator) {
        coordinator.teardown()
    }

    func applySingleLineProps(to field: UITextField, coordinator: Coordinator) {
        let props = descriptor.props
        let prev = coordinator.lastApplied
        if prev == nil || prev?.props.placeholder != props.placeholder {
            field.placeholder = props.placeholder
        }
        if prev == nil || prev?.props.secure != props.secure {
            field.isSecureTextEntry = props.secure
        }
        if prev == nil || prev?.props.disabled != props.disabled {
            field.isEnabled = !props.disabled
        }
        if prev == nil || prev?.props.hintInput != props.hintInput {
            NvTextInputHints.apply(props.hintInput, to: field)
        }
        #if !os(visionOS) && !targetEnvironment(macCatalyst)
        if prev == nil || prev?.conversationContext != descriptor.conversationContext || prev?.props.secure != props.secure {
            NvConversationContext.apply(descriptor.conversationContext, secure: props.secure, to: field)
        }
        #endif
        if prev == nil || prev?.style != descriptor.style {
            field.font = nvUiFont(for: descriptor.style)
            field.textColor = nvUiColor(for: descriptor.style.color)
            field.textAlignment = NvSelectableTextBuilder.alignment(descriptor.style.align)
        }
        if prev == nil || prev?.accessibilityLabel != descriptor.accessibilityLabel ||
            prev?.accessibilityHint != descriptor.accessibilityHint
        {
            field.accessibilityLabel = descriptor.accessibilityLabel
            field.accessibilityHint = descriptor.accessibilityHint
        }
        coordinator.lastApplied = descriptor

        let hasMarked = field.markedTextRange != nil
        if !hasMarked && coordinator.state.isComposing {
            coordinator.state.deferAppValue(props.value, valueGen: props.valueGen)
            coordinator.scheduleSilentCompositionReconcile()
        } else if coordinator.state.shouldApplyAppValue(
            props.value, valueGen: props.valueGen, currentShownText: field.text ?? "", hasMarkedText: hasMarked
        ) {
            coordinator.state.withHostWrite {
                Coordinator.writePreservingSelection(props.value, to: field)
            }
            coordinator.state.recordHostSelection(Coordinator.readSelection(from: field))
            coordinator.appliedSpans = nil
        }
        let spans = resolveEffectiveSpans(descriptor: descriptor, store: controller.store)
        coordinator.state.withHostWrite {
            nvApplyUiTextFieldSpans(
                field,
                style: descriptor.style,
                spans: spans,
                secure: props.secure,
                hasMarked: hasMarked,
                appliedState: &coordinator.appliedSpans
            )
        }
        coordinator.syncSelection(in: field, props: props, hasMarked: hasMarked)
    }

    func applyMultilineProps(to tv: UITextView, coordinator: Coordinator) {
        let props = descriptor.props
        let prev = coordinator.lastApplied
        if prev == nil || prev?.props.disabled != props.disabled || prev?.props.readOnly != props.readOnly {
            tv.isEditable = !props.readOnly && !props.disabled
            tv.isSelectable = !props.disabled
        }
        if prev == nil || prev?.props.hintInput != props.hintInput {
            NvTextInputHints.apply(props.hintInput, to: tv)
        }
        #if !os(visionOS) && !targetEnvironment(macCatalyst)
        if prev == nil || prev?.conversationContext != descriptor.conversationContext || prev?.props.secure != props.secure {
            NvConversationContext.apply(descriptor.conversationContext, secure: props.secure, to: tv)
        }
        #endif
        if prev == nil || prev?.props.placeholder != props.placeholder {
            coordinator.placeholderLabel?.text = props.placeholder
        }
        if prev == nil || prev?.style != descriptor.style {
            let fg = nvUiColor(for: descriptor.style.color)
            tv.font = nvUiFont(for: descriptor.style)
            tv.textColor = fg
            tv.textAlignment = NvSelectableTextBuilder.alignment(descriptor.style.align)
            coordinator.placeholderLabel?.font = tv.font
            coordinator.placeholderLabel?.textColor = fg.withAlphaComponent(0.45)
        }
        if prev == nil || prev?.accessibilityLabel != descriptor.accessibilityLabel ||
            prev?.accessibilityHint != descriptor.accessibilityHint
        {
            tv.accessibilityLabel = descriptor.accessibilityLabel
            tv.accessibilityHint = descriptor.accessibilityHint
        }
        coordinator.placeholderLabel?.isHidden = !tv.text.isEmpty || props.placeholder.isEmpty
        coordinator.lastApplied = descriptor

        let hasMarked = tv.markedTextRange != nil
        if !hasMarked && coordinator.state.isComposing {
            coordinator.state.deferAppValue(props.value, valueGen: props.valueGen)
            coordinator.scheduleSilentCompositionReconcile()
        } else if coordinator.state.shouldApplyAppValue(
            props.value, valueGen: props.valueGen, currentShownText: tv.text ?? "", hasMarkedText: hasMarked
        ) {
            coordinator.state.withHostWrite {
                Coordinator.writePreservingSelection(props.value, to: tv)
            }
            coordinator.state.recordHostSelection(NvTextSelection.fromUtf16Range(tv.selectedRange, in: tv.text ?? ""))
            coordinator.appliedSpans = nil
            coordinator.placeholderLabel?.isHidden = !props.value.isEmpty || props.placeholder.isEmpty
        }
        let spans = resolveEffectiveSpans(descriptor: descriptor, store: controller.store)
        coordinator.state.withHostWrite {
            nvApplyUiTextViewSpans(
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
    final class Coordinator: NSObject, UITextFieldDelegate, UITextViewDelegate, NvTextInputPlatformCoordinator {
        var descriptor: NvTextInputDescriptor
        var lastApplied: NvTextInputDescriptor?
        var appliedSpans: NvAppliedSpansState?
        let controller: NvSurfaceController
        let state = NvControlledTextState()
        weak var textField: UITextField?
        weak var textView: UITextView?
        weak var placeholderLabel: UILabel?
        private var pendingSilentReconcile = false

        init(descriptor: NvTextInputDescriptor, controller: NvSurfaceController) {
            self.descriptor = descriptor
            self.controller = controller
        }

        func teardown() {
            textField?.removeTarget(self, action: #selector(onTextFieldEditingChanged(_:)), for: .editingChanged)
            textField?.delegate = nil
            textView?.delegate = nil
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
                        self.textViewDidChange(tv)
                    } else if let field = self.textField {
                        self.onTextFieldEditingChanged(field)
                    }
                }
            }
        }

        static func writePreservingSelection(_ text: String, to field: UITextField) {
            // Capture integer selection offsets BEFORE mutating `field.text` (#8).
            let prevOffsets: (Int, Int)? = field.selectedTextRange.map { prev in
                (
                    field.offset(from: field.beginningOfDocument, to: prev.start),
                    field.offset(from: field.beginningOfDocument, to: prev.end)
                )
            }
            field.text = text
            if let (rawStart, rawEnd) = prevOffsets {
                let start = max(0, rawStart)
                let sel = NvTextSelection.preservedUtf16Range(
                    NSRange(location: start, length: max(rawEnd, start) - start), in: text
                )
                if let s = field.position(from: field.beginningOfDocument, offset: sel.location),
                   let e = field.position(from: field.beginningOfDocument, offset: NSMaxRange(sel))
                {
                    field.selectedTextRange = field.textRange(from: s, to: e)
                }
            }
        }

        static func writePreservingSelection(_ text: String, to tv: UITextView) {
            let prev = tv.selectedRange
            tv.text = text
            tv.selectedRange = NvTextSelection.preservedUtf16Range(prev, in: text)
        }

        static func readSelection(from field: UITextField) -> NvTextSelection? {
            guard let range = field.selectedTextRange else { return nil }
            let text = field.text ?? ""
            let start = max(0, field.offset(from: field.beginningOfDocument, to: range.start))
            let end = max(0, field.offset(from: field.beginningOfDocument, to: range.end))
            return NvTextSelection.fromUtf16Range(NSRange(location: min(start, end), length: abs(end - start)), in: text)
        }

        @discardableResult
        static func writeSelection(_ selection: NvTextSelection, to field: UITextField) -> Bool {
            let text = field.text ?? ""
            let range = selection.toUtf16Range(in: text)
            let utf16Len = (text as NSString).length
            let loc = min(range.location, utf16Len)
            let len = min(range.length, utf16Len - loc)
            guard let start = field.position(from: field.beginningOfDocument, offset: loc),
                  let end = field.position(from: field.beginningOfDocument, offset: loc + len)
            else { return false }
            field.selectedTextRange = field.textRange(from: start, to: end)
            return true
        }

        static func writeSelection(_ selection: NvTextSelection, to tv: UITextView) {
            let text = tv.text ?? ""
            let range = selection.toUtf16Range(in: text)
            let utf16Len = (text as NSString).length
            let loc = min(range.location, utf16Len)
            tv.selectedRange = NSRange(location: loc, length: min(range.length, utf16Len - loc))
        }

        func syncSelection(in field: UITextField, props: NvTextInputProps, hasMarked: Bool) {
            let req = NvTextSelection(anchor: props.selectionStart, focus: props.selectionEnd)
            guard let target = state.shouldApplyAppSelection(
                req, selectionGen: props.selectionGen, currentShownText: field.text ?? "", hasMarkedText: hasMarked
            ) else { return }
            let applied = state.withHostWrite { Self.writeSelection(target, to: field) }
            if !applied { state.deferUnappliedSelection(target) }
        }

        func syncSelection(in tv: UITextView, props: NvTextInputProps, hasMarked: Bool) {
            let req = NvTextSelection(anchor: props.selectionStart, focus: props.selectionEnd)
            guard let target = state.shouldApplyAppSelection(
                req, selectionGen: props.selectionGen, currentShownText: tv.text ?? "", hasMarkedText: hasMarked
            ) else { return }
            state.withHostWrite { Self.writeSelection(target, to: tv) }
        }

        private func emit(_ actions: [NvTextInputAction]) {
            dispatchTextInputActions(actions, nodeId: descriptor.id, controller: controller)
        }

        func textFieldShouldBeginEditing(_ textField: UITextField) -> Bool {
            !descriptor.props.readOnly && !descriptor.props.disabled
        }

        func reapplySpans(force: Bool = false) {
            if force { appliedSpans = nil }
            let spans = resolveEffectiveSpans(descriptor: descriptor, store: controller.store)
            if let tv = textView {
                state.withHostWrite {
                    nvApplyUiTextViewSpans(
                        tv,
                        style: descriptor.style,
                        spans: spans,
                        hasMarked: tv.markedTextRange != nil,
                        appliedState: &appliedSpans
                    )
                }
            } else if let field = textField {
                state.withHostWrite {
                    nvApplyUiTextFieldSpans(
                        field,
                        style: descriptor.style,
                        spans: spans,
                        secure: descriptor.props.secure,
                        hasMarked: field.markedTextRange != nil,
                        appliedState: &appliedSpans
                    )
                }
            }
        }

        func textFieldDidBeginEditing(_ textField: UITextField) {
            emit(state.handleFocusChange(true))
            let hasMarked = textField.markedTextRange != nil
            if let pending = state.takePendingSelection(currentShownText: textField.text ?? "", hasMarkedText: hasMarked) {
                let applied = state.withHostWrite { Self.writeSelection(pending, to: textField) }
                if !applied { state.deferUnappliedSelection(pending) }
            }
        }

        func textFieldDidEndEditing(_ textField: UITextField) {
            let wasComposing = state.isComposing
            emit(state.handleFocusChange(false))
            if wasComposing { reapplySpans(force: true) }
        }

        func textFieldDidChangeSelection(_ textField: UITextField) {
            guard !state.isWritingFromHost, textField.markedTextRange == nil else { return }
            if state.isComposing {
                onTextFieldEditingChanged(textField)
                return
            }
            guard let sel = Self.readSelection(from: textField) else { return }
            emit(state.handleUserSelectionChange(
                sel, hasMarkedText: false, listensSelectionChange: descriptor.props.listensSelectionChange
            ))
        }

        private func shouldAllowReplacement(
            current: String, range: NSRange, replacement: String, hasMarkedText: Bool
        ) -> Bool {
            guard !descriptor.props.readOnly, !descriptor.props.disabled else { return false }
            return NvTextInputHints.shouldAllowReplacement(
                current: current,
                range: range,
                replacement: replacement,
                maxLength: descriptor.props.maxLength,
                hasMarkedText: hasMarkedText
            )
        }

        func textField(_ textField: UITextField, shouldChangeCharactersIn range: NSRange, replacementString string: String) -> Bool {
            shouldAllowReplacement(
                current: textField.text ?? "", range: range, replacement: string,
                hasMarkedText: textField.markedTextRange != nil
            )
        }

        @objc func onTextFieldEditingChanged(_ field: UITextField) {
            let wasComposing = state.isComposing
            let markedRange = field.markedTextRange
            let hasMarked = markedRange != nil
            let markedText = markedRange.flatMap { field.text(in: $0) }
            state.processNativeEdit(
                currentText: field.text ?? "",
                hasMarkedText: hasMarked,
                markedText: markedText,
                maxLength: descriptor.props.maxLength,
                isSynchronous: controller.dispatchesSynchronously,
                dispatch: emit,
                readAppValue: { controller.store.textInputValue(for: descriptor.id) },
                readValueGen: { self.controller.store.textInputValueGen(for: self.descriptor.id) },
                currentSelection: { Self.readSelection(from: field) },
                readSelection: { self.controller.store.textInputSelection(for: self.descriptor.id) },
                writeText: { Self.writePreservingSelection($0, to: field) },
                writeSelection: { Self.writeSelection($0, to: field) }
            )
            if wasComposing && !hasMarked { reapplySpans(force: true) }
        }

        func textFieldShouldReturn(_ textField: UITextField) -> Bool {
            guard !descriptor.props.readOnly, !descriptor.props.disabled else { return false }
            let hasMarked = textField.markedTextRange != nil
            let sel = !hasMarked ? Self.readSelection(from: textField) : nil
            let actions = state.handleSubmitActions(
                currentText: textField.text ?? "", hasMarkedText: hasMarked, selection: sel
            )
            guard !actions.isEmpty else { return false }
            emit(actions)
            return true
        }

        func textViewDidBeginEditing(_ textView: UITextView) {
            emit(state.handleFocusChange(true))
            let hasMarked = textView.markedTextRange != nil
            if let pending = state.takePendingSelection(currentShownText: textView.text ?? "", hasMarkedText: hasMarked) {
                state.withHostWrite { Self.writeSelection(pending, to: textView) }
            }
        }

        func textViewDidEndEditing(_ textView: UITextView) {
            let wasComposing = state.isComposing
            emit(state.handleFocusChange(false))
            if wasComposing { reapplySpans(force: true) }
        }

        func textView(_ textView: UITextView, shouldChangeTextIn range: NSRange, replacementText text: String) -> Bool {
            shouldAllowReplacement(
                current: textView.text ?? "", range: range, replacement: text,
                hasMarkedText: textView.markedTextRange != nil
            )
        }

        func textViewDidChangeSelection(_ textView: UITextView) {
            guard !state.isWritingFromHost, textView.markedTextRange == nil else { return }
            if state.isComposing {
                textViewDidChange(textView)
                return
            }
            guard let sel = NvTextSelection.fromUtf16Range(textView.selectedRange, in: textView.text ?? "") else { return }
            emit(state.handleUserSelectionChange(
                sel, hasMarkedText: false, listensSelectionChange: descriptor.props.listensSelectionChange
            ))
        }

        func textViewDidChange(_ textView: UITextView) {
            let wasComposing = state.isComposing
            let markedRange = textView.markedTextRange
            let hasMarked = markedRange != nil
            let markedText = markedRange.flatMap { textView.text(in: $0) }
            placeholderLabel?.isHidden = !(textView.text ?? "").isEmpty || descriptor.props.placeholder.isEmpty
            state.processNativeEdit(
                currentText: textView.text ?? "",
                hasMarkedText: hasMarked,
                markedText: markedText,
                maxLength: descriptor.props.maxLength,
                isSynchronous: controller.dispatchesSynchronously,
                dispatch: emit,
                readAppValue: { controller.store.textInputValue(for: descriptor.id) },
                readValueGen: { self.controller.store.textInputValueGen(for: self.descriptor.id) },
                currentSelection: { NvTextSelection.fromUtf16Range(textView.selectedRange, in: textView.text ?? "") },
                readSelection: { self.controller.store.textInputSelection(for: self.descriptor.id) },
                writeText: { [weak self] next in
                    Self.writePreservingSelection(next, to: textView)
                    self?.placeholderLabel?.isHidden = !next.isEmpty || (self?.descriptor.props.placeholder.isEmpty ?? true)
                },
                writeSelection: { sel in
                    Self.writeSelection(sel, to: textView)
                    return true
                }
            )
            if wasComposing && !hasMarked { reapplySpans(force: true) }
        }
    }
}

#elseif !os(macOS)

internal struct NvFallbackTextInputView: View {
    let descriptor: NvTextInputDescriptor
    let controller: NvSurfaceController
    @State private var text: String = ""

    var body: some View {
        Group {
            if descriptor.props.secure {
                SecureField(descriptor.props.placeholder, text: $text)
            } else {
                TextField(descriptor.props.placeholder, text: $text)
            }
        }
        .disabled(descriptor.props.disabled || descriptor.props.readOnly)
        .onAppear { text = descriptor.props.value }
        .onChange(of: descriptor.props.value) { text = $0 }
        .onChange(of: text) { next in
            guard next != descriptor.props.value else { return }
            dispatchTextInputActions([.textChange(next)], nodeId: descriptor.id, controller: controller)
        }
        .onSubmit {
            dispatchTextInputActions([.submit(text)], nodeId: descriptor.id, controller: controller)
        }
    }
}

#endif
