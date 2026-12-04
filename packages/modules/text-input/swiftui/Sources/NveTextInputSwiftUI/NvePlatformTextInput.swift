import CoreGraphics
import CoreText
import Foundation
import NveHost
import NveSwiftUI
import NveTextInputApple
import SwiftUI

#if os(macOS)
import AppKit
#endif

/// Platform-backed editable text input overlay (`NSTextField`/`NSTextView` on macOS,
/// `UITextField`/`UITextView` on iOS / visionOS) with IME guards and controlled-echo suppression
/// backed by `NveTextInputApple.NveControlledTextState` and `NveTextInputApple.NveTextInputHints`.
public struct NvePlatformTextInput: View {
    public let descriptor: NveTextInputDescriptor
    public let controller: NveSurfaceController

    public init(descriptor: NveTextInputDescriptor, controller: NveSurfaceController) {
        self.descriptor = descriptor
        self.controller = controller
    }

    public var body: some View {
        #if os(macOS)
        NveMacTextInputRepresentable(descriptor: descriptor, controller: controller)
        #elseif canImport(UIKit) && !os(watchOS) && !os(tvOS)
        NveUIKitTextInputRepresentable(descriptor: descriptor, controller: controller)
        #else
        NveFallbackTextInputView(descriptor: descriptor, controller: controller)
        #endif
    }
}

@MainActor
internal func dispatchTextInputActions(
    _ actions: [NveTextInputAction],
    nodeId: NodeId,
    controller: NveSurfaceController
) {
    guard !actions.isEmpty else { return }
    let sid = controller.surfaceId
    let ts = NveEvent.nowUs()
    controller.dispatchBatch { batch in
        for action in actions {
            action.push(into: &batch, surface: sid, node: nodeId, timestamp: ts)
        }
    }
}

// MARK: - macOS (`NSTextField` / `NSSecureTextField` / `NSTextView`)

#if os(macOS)

private func macAlignment(_ align: NveTextAlign) -> NSTextAlignment {
    switch align {
    case .center: .center
    case .right, .end: .right
    case .justify: .justified
    case .left: .left
    case .start: .natural
    }
}

private func macFont(for style: NveTextStyle) -> NSFont {
    if let ct = NveTypographyEngine.shared.font(
        size: style.fontSize, weight: style.fontWeight, italic: style.italic, family: style.fontFamily)
    {
        return ct as NSFont
    }
    return NSFont.systemFont(ofSize: style.fontSize)
}

private func macColor(for c: NveColor?) -> NSColor {
    guard let c else { return .labelColor }
    return NSColor(srgbRed: c.red, green: c.green, blue: c.blue, alpha: c.alpha)
}

@MainActor
internal final class NvePlatformNSTextView: NSTextView {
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

@MainActor
internal struct NveMacTextInputRepresentable: NSViewRepresentable {
    let descriptor: NveTextInputDescriptor
    let controller: NveSurfaceController

    func makeCoordinator() -> Coordinator {
        Coordinator(descriptor: descriptor, controller: controller)
    }

    func makeNSView(context: Context) -> NveMacClippedOverlayHostView {
        let content: NSView
        if descriptor.props.multiline {
            let scroll = NSScrollView(frame: .zero)
            scroll.drawsBackground = false
            scroll.borderType = .noBorder
            scroll.hasVerticalScroller = true
            scroll.autohidesScrollers = true
            let tv = NvePlatformNSTextView(frame: .zero)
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
            let field = descriptor.props.secure ? NSSecureTextField(frame: .zero) : NSTextField(frame: .zero)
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
        let host = NveMacClippedOverlayHostView(contentView: content)
        updateHostGeometry(host)
        return host
    }

    func updateNSView(_ nsView: NveMacClippedOverlayHostView, context: Context) {
        context.coordinator.descriptor = descriptor
        updateHostGeometry(nsView)
        if let tv = context.coordinator.textView {
            applyMultilineProps(to: tv, coordinator: context.coordinator)
        } else if let field = context.coordinator.textField {
            applySingleLineProps(to: field, coordinator: context.coordinator)
        }
    }

    static func dismantleNSView(_ nsView: NveMacClippedOverlayHostView, coordinator: Coordinator) {
        coordinator.teardown()
    }

    private func updateHostGeometry(_ host: NveMacClippedOverlayHostView) {
        let outer = descriptor.visibleClip.map { descriptor.frame.intersection($0) } ?? descriptor.frame
        let offset = CGPoint(x: descriptor.frame.minX - outer.minX, y: descriptor.frame.minY - outer.minY)
        host.contentRect = CGRect(origin: offset, size: descriptor.frame.size)
    }

    private func applySingleLineProps(to field: NSTextField, coordinator: Coordinator) {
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
            NveTextInputHints.apply(props.hintInput, to: field)
        }
        if prev == nil || prev?.style != descriptor.style {
            field.font = macFont(for: descriptor.style)
            field.textColor = macColor(for: descriptor.style.color)
            field.alignment = macAlignment(descriptor.style.align)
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
        }
    }

    private func applyMultilineProps(to tv: NvePlatformNSTextView, coordinator: Coordinator) {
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
            let fg = macColor(for: descriptor.style.color)
            tv.font = macFont(for: descriptor.style)
            tv.textColor = fg
            tv.insertionPointColor = fg
            tv.alignment = macAlignment(descriptor.style.align)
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
        }
    }

    @MainActor
    final class Coordinator: NSObject, NSTextFieldDelegate, NSTextViewDelegate {
        var descriptor: NveTextInputDescriptor
        var lastApplied: NveTextInputDescriptor?
        let controller: NveSurfaceController
        let state = NveControlledTextState()
        weak var textField: NSTextField?
        weak var textView: NvePlatformNSTextView?
        private var pendingSilentReconcile = false

        init(descriptor: NveTextInputDescriptor, controller: NveSurfaceController) {
            self.descriptor = descriptor
            self.controller = controller
        }

        func teardown() {
            textField?.delegate = nil
            textView?.delegate = nil
            textView?.onMarkedTextChanged = nil
            let actions: [NveTextInputAction]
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
                let utf16Len = (text as NSString).length
                let clampedLoc = min(sel.location, utf16Len)
                editor.setSelectedRange(NSRange(location: clampedLoc, length: min(sel.length, utf16Len - clampedLoc)))
            }
        }

        static func writePreservingSelection(_ text: String, to tv: NSTextView) {
            let prevSel = tv.selectedRange()
            tv.string = text
            let utf16Len = (text as NSString).length
            let clampedLoc = min(prevSel.location, utf16Len)
            tv.setSelectedRange(NSRange(location: clampedLoc, length: min(prevSel.length, utf16Len - clampedLoc)))
        }

        private func emit(_ actions: [NveTextInputAction]) {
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

        func controlTextDidBeginEditing(_ obj: Notification) { emit(state.handleFocusChange(true)) }
        func controlTextDidEndEditing(_ obj: Notification) { emit(state.handleFocusChange(false)) }

        func controlTextDidChange(_ obj: Notification) {
            guard let field = obj.object as? NSTextField else { return }
            let editor = (obj.userInfo?["NSFieldEditor"] as? NSTextView) ?? (field.currentEditor() as? NSTextView)
            handleTextFieldEdit(field, editor: editor)
        }

        func handleTextFieldEdit(_ field: NSTextField, editor: NSTextView?) {
            let marked = markedText(in: editor)
            state.processNativeEdit(
                currentText: field.stringValue,
                hasMarkedText: marked.hasMarked,
                markedText: marked.text,
                maxLength: descriptor.props.maxLength,
                isSynchronous: controller.dispatchesSynchronously,
                dispatch: emit,
                readAppValue: { controller.store.textInputValue(for: descriptor.id) },
                readValueGen: { self.controller.store.valueGeneration(for: UInt64(self.descriptor.id.raw)) },
                writeText: { Self.writePreservingSelection($0, to: field, editor: editor) }
            )
        }

        func control(_ control: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
            guard commandSelector == #selector(NSResponder.insertNewline(_:)),
                  let field = control as? NSTextField,
                  !descriptor.props.readOnly, !descriptor.props.disabled
            else { return false }
            let marked = markedText(in: textView)
            let actions = state.handleSubmitActions(currentText: field.stringValue, hasMarkedText: marked.hasMarked)
            guard !actions.isEmpty else { return false }
            emit(actions)
            return true
        }

        func textDidBeginEditing(_ notification: Notification) { emit(state.handleFocusChange(true)) }
        func textDidEndEditing(_ notification: Notification) { emit(state.handleFocusChange(false)) }

        func textDidChange(_ notification: Notification) {
            guard let tv = notification.object as? NSTextView else { return }
            if let ptv = tv as? NvePlatformNSTextView, ptv.isInInsertText { return }
            handleTextViewEdit(tv)
        }

        func textViewDidChangeSelection(_ notification: Notification) {
            guard let tv = notification.object as? NSTextView, state.isComposing else { return }
            if let ptv = tv as? NvePlatformNSTextView, ptv.isInInsertText { return }
            let marked = markedText(in: tv)
            if !marked.hasMarked { handleTextViewEdit(tv) }
        }

        func handleTextViewEdit(_ tv: NSTextView) {
            let marked = markedText(in: tv)
            state.processNativeEdit(
                currentText: tv.string,
                hasMarkedText: marked.hasMarked,
                markedText: marked.text,
                maxLength: descriptor.props.maxLength,
                isSynchronous: controller.dispatchesSynchronously,
                dispatch: emit,
                readAppValue: { controller.store.textInputValue(for: descriptor.id) },
                readValueGen: { self.controller.store.valueGeneration(for: UInt64(self.descriptor.id.raw)) },
                writeText: { Self.writePreservingSelection($0, to: tv) }
            )
        }
    }
}

#endif
