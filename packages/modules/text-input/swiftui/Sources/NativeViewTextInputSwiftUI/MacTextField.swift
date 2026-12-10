#if os(macOS)
import AppKit

/// Focus edges of a single-line input that AppKit's delegate callbacks miss:
/// `controlTextDidBeginEditing` fires only on the first text mutation (never on click, Tab,
/// `makeFirstResponder` or a read-only field) and `controlTextDidEndEditing` fires before the
/// cell takes its value back from the field editor.
@MainActor
internal protocol NvFieldEditorHooks: AnyObject {
    /// The field became first responder and `field.currentEditor()` is its attached field editor.
    func fieldEditorDidAttach(_ field: NSTextField)
    /// Editing ended and the field editor detached: the field draws its own attributed value again.
    func fieldEditorDidDetach(_ field: NSTextField)
}

/// `NSTextField` reporting field-editor attach/detach to an ``NvFieldEditorHooks`` delegate. Like
/// a web `readonly` input, a selectable read-only field accepts first responder so its text can be
/// selected.
@MainActor
internal final class NvPlatformNSTextField: NSTextField {
    override var acceptsFirstResponder: Bool { !refusesFirstResponder && isEnabled && isSelectable }

    override func becomeFirstResponder() -> Bool {
        guard super.becomeFirstResponder() else { return false }
        (delegate as? NvFieldEditorHooks)?.fieldEditorDidAttach(self)
        return true
    }

    override func textDidEndEditing(_ notification: Notification) {
        super.textDidEndEditing(notification)
        (delegate as? NvFieldEditorHooks)?.fieldEditorDidDetach(self)
    }
}

/// The secure-entry ``NvPlatformNSTextField`` (`NSSecureTextField` keeps its bullet echo).
@MainActor
internal final class NvPlatformNSSecureTextField: NSSecureTextField {
    override var acceptsFirstResponder: Bool { !refusesFirstResponder && isEnabled && isSelectable }

    override func becomeFirstResponder() -> Bool {
        guard super.becomeFirstResponder() else { return false }
        (delegate as? NvFieldEditorHooks)?.fieldEditorDidAttach(self)
        return true
    }

    override func textDidEndEditing(_ notification: Notification) {
        super.textDidEndEditing(notification)
        (delegate as? NvFieldEditorHooks)?.fieldEditorDidDetach(self)
    }
}
#endif
