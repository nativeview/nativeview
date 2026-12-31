//! W3C `KeyboardEvent.code` and `KeyboardEvent.key` translation from `winit::keyboard` types
//! with zero heap allocations.

use nativeview_abi::{InteractionEvent, NodeId};
use nativeview_store::NodeStore;
use nativeview_tables::tables::Interaction;
use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};

#[inline]
pub(crate) fn has_keydown_listener(store: &NodeStore, id: NodeId) -> bool {
    store.try_row::<Interaction>(id).is_some_and(|i| {
        let l = i.listeners();
        l.contains(InteractionEvent::KeyDown) || l.contains(InteractionEvent::KeyUp)
    })
}

pub(crate) fn find_keydown_target_from(store: &NodeStore, start: NodeId) -> NodeId {
    let mut cur = start;
    for _ in 0..nativeview_layout::MAX_TREE_DEPTH {
        if store.is_live(cur) && has_keydown_listener(store, cur) {
            return cur;
        }
        let Some(parent) = store.parent(cur) else {
            break;
        };
        if parent == cur {
            break;
        }
        cur = parent;
    }
    start
}

/// Maps a `winit` [`PhysicalKey`] to its canonical W3C `KeyboardEvent.code` string, or `""` when
/// unidentified/unmapped.
#[inline]
pub fn winit_physical_key_code(physical: PhysicalKey) -> &'static str {
    let PhysicalKey::Code(code) = physical else {
        return "";
    };
    match code {
        KeyCode::KeyA => "KeyA",
        KeyCode::KeyB => "KeyB",
        KeyCode::KeyC => "KeyC",
        KeyCode::KeyD => "KeyD",
        KeyCode::KeyE => "KeyE",
        KeyCode::KeyF => "KeyF",
        KeyCode::KeyG => "KeyG",
        KeyCode::KeyH => "KeyH",
        KeyCode::KeyI => "KeyI",
        KeyCode::KeyJ => "KeyJ",
        KeyCode::KeyK => "KeyK",
        KeyCode::KeyL => "KeyL",
        KeyCode::KeyM => "KeyM",
        KeyCode::KeyN => "KeyN",
        KeyCode::KeyO => "KeyO",
        KeyCode::KeyP => "KeyP",
        KeyCode::KeyQ => "KeyQ",
        KeyCode::KeyR => "KeyR",
        KeyCode::KeyS => "KeyS",
        KeyCode::KeyT => "KeyT",
        KeyCode::KeyU => "KeyU",
        KeyCode::KeyV => "KeyV",
        KeyCode::KeyW => "KeyW",
        KeyCode::KeyX => "KeyX",
        KeyCode::KeyY => "KeyY",
        KeyCode::KeyZ => "KeyZ",
        KeyCode::Digit0 => "Digit0",
        KeyCode::Digit1 => "Digit1",
        KeyCode::Digit2 => "Digit2",
        KeyCode::Digit3 => "Digit3",
        KeyCode::Digit4 => "Digit4",
        KeyCode::Digit5 => "Digit5",
        KeyCode::Digit6 => "Digit6",
        KeyCode::Digit7 => "Digit7",
        KeyCode::Digit8 => "Digit8",
        KeyCode::Digit9 => "Digit9",
        KeyCode::Minus => "Minus",
        KeyCode::Equal => "Equal",
        KeyCode::BracketLeft => "BracketLeft",
        KeyCode::BracketRight => "BracketRight",
        KeyCode::Backslash => "Backslash",
        KeyCode::Semicolon => "Semicolon",
        KeyCode::Quote => "Quote",
        KeyCode::Backquote => "Backquote",
        KeyCode::Comma => "Comma",
        KeyCode::Period => "Period",
        KeyCode::Slash => "Slash",
        KeyCode::IntlBackslash => "IntlBackslash",
        KeyCode::Space => "Space",
        KeyCode::Enter => "Enter",
        KeyCode::Escape => "Escape",
        KeyCode::Tab => "Tab",
        KeyCode::Backspace => "Backspace",
        KeyCode::Delete => "Delete",
        KeyCode::Home => "Home",
        KeyCode::End => "End",
        KeyCode::PageUp => "PageUp",
        KeyCode::PageDown => "PageDown",
        KeyCode::ArrowUp => "ArrowUp",
        KeyCode::ArrowDown => "ArrowDown",
        KeyCode::ArrowLeft => "ArrowLeft",
        KeyCode::ArrowRight => "ArrowRight",
        KeyCode::F1 => "F1",
        KeyCode::F2 => "F2",
        KeyCode::F3 => "F3",
        KeyCode::F4 => "F4",
        KeyCode::F5 => "F5",
        KeyCode::F6 => "F6",
        KeyCode::F7 => "F7",
        KeyCode::F8 => "F8",
        KeyCode::F9 => "F9",
        KeyCode::F10 => "F10",
        KeyCode::F11 => "F11",
        KeyCode::F12 => "F12",
        KeyCode::Numpad0 => "Numpad0",
        KeyCode::Numpad1 => "Numpad1",
        KeyCode::Numpad2 => "Numpad2",
        KeyCode::Numpad3 => "Numpad3",
        KeyCode::Numpad4 => "Numpad4",
        KeyCode::Numpad5 => "Numpad5",
        KeyCode::Numpad6 => "Numpad6",
        KeyCode::Numpad7 => "Numpad7",
        KeyCode::Numpad8 => "Numpad8",
        KeyCode::Numpad9 => "Numpad9",
        KeyCode::NumpadEnter => "NumpadEnter",
        KeyCode::NumpadAdd => "NumpadAdd",
        KeyCode::NumpadSubtract => "NumpadSubtract",
        KeyCode::ShiftLeft => "ShiftLeft",
        KeyCode::ShiftRight => "ShiftRight",
        KeyCode::ControlLeft => "ControlLeft",
        KeyCode::ControlRight => "ControlRight",
        KeyCode::AltLeft => "AltLeft",
        KeyCode::AltRight => "AltRight",
        KeyCode::SuperLeft => "MetaLeft",
        KeyCode::SuperRight => "MetaRight",
        KeyCode::CapsLock => "CapsLock",
        KeyCode::NumLock => "NumLock",
        KeyCode::ScrollLock => "ScrollLock",
        KeyCode::Fn => "Fn",
        KeyCode::FnLock => "FnLock",
        _ => "",
    }
}

/// Maps a `winit` logical [`Key`] to its W3C `KeyboardEvent.key` string slice (zero allocations).
#[inline]
pub fn winit_key_str(key: &Key) -> Option<&str> {
    match key {
        Key::Character(s) => (!s.is_empty()).then_some(s.as_str()),
        Key::Named(named) => match named {
            NamedKey::Enter => Some("Enter"),
            NamedKey::Escape => Some(nativeview_abi::CLOSE_KEY_ESCAPE),
            NamedKey::Space => Some(" "),
            NamedKey::Tab => Some("Tab"),
            NamedKey::Backspace => Some("Backspace"),
            NamedKey::Delete => Some("Delete"),
            NamedKey::ArrowUp => Some("ArrowUp"),
            NamedKey::ArrowDown => Some("ArrowDown"),
            NamedKey::ArrowLeft => Some("ArrowLeft"),
            NamedKey::ArrowRight => Some("ArrowRight"),
            NamedKey::Home => Some("Home"),
            NamedKey::End => Some("End"),
            NamedKey::PageUp => Some("PageUp"),
            NamedKey::PageDown => Some("PageDown"),
            NamedKey::F1 => Some("F1"),
            NamedKey::F2 => Some("F2"),
            NamedKey::F3 => Some("F3"),
            NamedKey::F4 => Some("F4"),
            NamedKey::F5 => Some("F5"),
            NamedKey::F6 => Some("F6"),
            NamedKey::F7 => Some("F7"),
            NamedKey::F8 => Some("F8"),
            NamedKey::F9 => Some("F9"),
            NamedKey::F10 => Some("F10"),
            NamedKey::F11 => Some("F11"),
            NamedKey::F12 => Some("F12"),
            NamedKey::ContextMenu => Some("ContextMenu"),
            NamedKey::Shift => Some("Shift"),
            NamedKey::Control => Some("Control"),
            NamedKey::Alt => Some("Alt"),
            NamedKey::AltGraph => Some("AltGraph"),
            // Command on a Mac, the logo key elsewhere.
            NamedKey::Super | NamedKey::Meta => Some("Meta"),
            NamedKey::Hyper => Some("Hyper"),
            NamedKey::CapsLock => Some("CapsLock"),
            NamedKey::NumLock => Some("NumLock"),
            NamedKey::ScrollLock => Some("ScrollLock"),
            NamedKey::Fn => Some("Fn"),
            NamedKey::FnLock => Some("FnLock"),
            NamedKey::Symbol => Some("Symbol"),
            NamedKey::SymbolLock => Some("SymbolLock"),
            NamedKey::Process => Some("Process"),
            _ => None,
        },
        Key::Dead(_) => Some("Dead"),
        Key::Unidentified(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use nativeview_abi::key_names::is_modifier_key;
    use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};

    use super::{winit_key_str, winit_physical_key_code};

    #[test]
    fn a_modifier_has_the_name_that_browsers_give_it() {
        for (key, name) in [
            (NamedKey::Shift, "Shift"),
            (NamedKey::Control, "Control"),
            (NamedKey::Alt, "Alt"),
            (NamedKey::AltGraph, "AltGraph"),
            (NamedKey::Super, "Meta"),
            (NamedKey::Meta, "Meta"),
            (NamedKey::Hyper, "Hyper"),
            (NamedKey::CapsLock, "CapsLock"),
            (NamedKey::NumLock, "NumLock"),
            (NamedKey::ScrollLock, "ScrollLock"),
            (NamedKey::Fn, "Fn"),
            (NamedKey::FnLock, "FnLock"),
            (NamedKey::Symbol, "Symbol"),
            (NamedKey::SymbolLock, "SymbolLock"),
        ] {
            assert_eq!(winit_key_str(&Key::Named(key)), Some(name));
            assert!(is_modifier_key(name), "{name}");
        }
        for (key, name) in [(KeyCode::ShiftRight, "ShiftRight"), (KeyCode::SuperLeft, "MetaLeft")] {
            assert_eq!(winit_physical_key_code(PhysicalKey::Code(key)), name);
        }
    }

    #[test]
    fn a_key_that_does_something_is_no_modifier() {
        for key in [NamedKey::Tab, NamedKey::Enter, NamedKey::Space, NamedKey::ArrowUp, NamedKey::F1, NamedKey::Escape] {
            assert!(!is_modifier_key(winit_key_str(&Key::Named(key)).expect("a name")), "{key:?}");
        }
        for key in ["a", "A", "", "shift", "Dead"] {
            assert!(!is_modifier_key(key), "{key:?}");
        }
    }
}
