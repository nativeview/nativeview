//! Canonical W3C `KeyboardEvent.key` string vocabulary shared across Rust and native hosts (F9).

/// W3C `KeyboardEvent.key` value for the Enter / Return key (`"Enter"`).
pub const ENTER: &str = "Enter";
/// W3C `KeyboardEvent.key` value for the Escape key (`"Escape"`).
pub const ESCAPE: &str = "Escape";
/// W3C `KeyboardEvent.key` value for the Tab key (`"Tab"`).
pub const TAB: &str = "Tab";
/// W3C `KeyboardEvent.key` value for the Backspace key (`"Backspace"`).
pub const BACKSPACE: &str = "Backspace";
/// W3C `KeyboardEvent.key` value for the forward Delete key (`"Delete"`).
pub const DELETE: &str = "Delete";
/// W3C `KeyboardEvent.key` value for the Space bar (`" "`).
pub const SPACE: &str = " ";
/// W3C `KeyboardEvent.key` value for the Up arrow key (`"ArrowUp"`).
pub const ARROW_UP: &str = "ArrowUp";
/// W3C `KeyboardEvent.key` value for the Down arrow key (`"ArrowDown"`).
pub const ARROW_DOWN: &str = "ArrowDown";
/// W3C `KeyboardEvent.key` value for the Left arrow key (`"ArrowLeft"`).
pub const ARROW_LEFT: &str = "ArrowLeft";
/// W3C `KeyboardEvent.key` value for the Right arrow key (`"ArrowRight"`).
pub const ARROW_RIGHT: &str = "ArrowRight";
/// W3C `KeyboardEvent.key` value for the Home key (`"Home"`).
pub const HOME: &str = "Home";
/// W3C `KeyboardEvent.key` value for the End key (`"End"`).
pub const END: &str = "End";
/// W3C `KeyboardEvent.key` value for the Page Up key (`"PageUp"`).
pub const PAGE_UP: &str = "PageUp";
/// W3C `KeyboardEvent.key` value for the Page Down key (`"PageDown"`).
pub const PAGE_DOWN: &str = "PageDown";
/// W3C `KeyboardEvent.key` value for the Insert key (`"Insert"`).
pub const INSERT: &str = "Insert";
/// W3C `KeyboardEvent.key` value for the Android/hardware Back navigation key (`"GoBack"`).
pub const GO_BACK: &str = "GoBack";
/// W3C `KeyboardEvent.key` sentinel when the OS could not identify the key (`"Unidentified"`).
pub const UNIDENTIFIED: &str = "Unidentified";

/// Whether `key` only changes what other keys or the pointer do. Nobody gets anywhere with it alone:
/// it shows no focus ring, closes no menu and ends no chord of shortcuts.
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
