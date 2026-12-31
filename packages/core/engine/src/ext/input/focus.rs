//! Whether people came to an element with keys. A browser says so with every focus event
//! ([`EventFlags::FOCUS_VISIBLE`]). The toolkit of a native host only says which view has the focus
//! now, so the runtime answers it from the input that it saw before, once for all hosts.
//!
//! [`EventFlags::FOCUS_VISIBLE`]: nativeview_abi::EventFlags::FOCUS_VISIBLE

use nativeview_abi::{EventBatchBuf, InteractionEvent, ValidatedEvent, ValidatedEvents};
use nativeview_tables::interaction::FocusModality;

/// Whether `key` (W3C `KeyboardEvent.key`) only changes what other keys or the pointer do. Nobody
/// gets anywhere with it alone.
#[must_use]
pub fn is_modifier_key(key: &str) -> bool {
    matches!(
        key,
        "Alt"
            | "AltGraph"
            | "CapsLock"
            | "Control"
            | "Fn"
            | "FnLock"
            | "Hyper"
            | "Meta"
            | "NumLock"
            | "OS"
            | "ScrollLock"
            | "Shift"
            | "Super"
            | "Symbol"
            | "SymbolLock"
    )
}

/// What people use after `event` if it was `before` until then.
#[inline]
#[must_use]
pub fn modality_after(before: FocusModality, event: &ValidatedEvent<'_>) -> FocusModality {
    match event.interaction() {
        Some(InteractionEvent::KeyDown) if !is_modifier_key(event.key()) => FocusModality::Keyboard,
        Some(InteractionEvent::PointerDown) => FocusModality::Pointer,
        _ => before,
    }
}

/// Whether `event` is a focus event that has to say that people came with keys, and does not.
#[inline]
fn lacks_mark(modality: FocusModality, event: &ValidatedEvent<'_>) -> bool {
    modality == FocusModality::Keyboard
        && event.interaction() == Some(InteractionEvent::Focus)
        && !event.focus_visible()
}

/// Whether [`annotate_focus_visible`] would change `events` (callers copy a borrowed batch only
/// then).
#[must_use]
pub fn needs_focus_visible(before: FocusModality, events: ValidatedEvents<'_>) -> bool {
    let mut modality = before;
    events.iter().any(|event| {
        modality = modality_after(modality, &event);
        lacks_mark(modality, &event)
    })
}

/// Marks every focus event of `events` that follows a key, in place. `before` is what people used
/// before the batch. Allocation-free.
pub fn annotate_focus_visible(before: FocusModality, events: &mut EventBatchBuf) {
    let mut modality = before;
    for index in 0..events.len() {
        let Some(event) = events.as_validated().get(index) else {
            break;
        };
        modality = modality_after(modality, &event);
        if lacks_mark(modality, &event) {
            events.set_focus_visible(index);
        }
    }
}
