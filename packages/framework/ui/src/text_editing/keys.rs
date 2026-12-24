//! Key chords every text editor shares.

use nativeview_abi::EventFlags;

use crate::undo_redo::UndoRedoKeyAction;

/// Returns the modifier of editor shortcuts (`B`, `I`, `Z`, `Enter`, ...): `Cmd` on Apple
/// platforms (leaving `Ctrl+B` / `Ctrl+E` / `Ctrl+K` to system text bindings), `Ctrl` elsewhere,
/// and either one on the Web (where the visitor's OS is not fixed at build time).
#[must_use]
#[inline]
pub fn editor_shortcut_modifier() -> EventFlags {
    if nativeview_style::PlatformKind::runtime().is_web() {
        EventFlags::MOD_META.union(EventFlags::MOD_CTRL)
    } else if nativeview_interop::traits::PlatformOs::runtime().is_apple() {
        EventFlags::MOD_META
    } else {
        EventFlags::MOD_CTRL
    }
}

/// Whether `flags` hold the shortcut modifier. Never with `Alt` (`AltGr` text input on Windows) or
/// during an IME composition.
fn is_shortcut(flags: EventFlags) -> bool {
    !flags.intersects(EventFlags::COMPOSING.union(EventFlags::MOD_ALT))
        && flags.intersects(editor_shortcut_modifier())
}

/// The lower-case letter of a shortcut chord, and whether `Shift` is held with it.
#[must_use]
pub fn shortcut_letter(key: &str, flags: EventFlags) -> Option<(char, bool)> {
    let mut chars = key.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else {
        return None;
    };
    is_shortcut(flags).then(|| {
        (
            c.to_ascii_lowercase(),
            flags.contains(EventFlags::MOD_SHIFT),
        )
    })
}

/// A command every text editor has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextKeyCommand {
    /// Undo or redo.
    History(UndoRedoKeyAction),
    /// `Cmd/Ctrl+Enter`.
    Submit,
    /// `Tab`.
    Indent,
    /// `Shift+Tab`.
    Outdent,
}

impl TextKeyCommand {
    /// The command of a key chord.
    #[must_use]
    pub fn from_key(key: &str, flags: EventFlags) -> Option<Self> {
        if let Some((letter, shift)) = shortcut_letter(key, flags) {
            return UndoRedoKeyAction::from_letter(letter, shift).map(Self::History);
        }
        match key {
            "Enter" if is_shortcut(flags) => Some(Self::Submit),
            "Tab"
                if !flags.intersects(
                    EventFlags::COMPOSING
                        .union(EventFlags::MOD_ALT)
                        .union(EventFlags::MOD_META)
                        .union(EventFlags::MOD_CTRL),
                ) =>
            {
                Some(if flags.contains(EventFlags::MOD_SHIFT) {
                    Self::Outdent
                } else {
                    Self::Indent
                })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod runtime_platform_shortcut_tests {
    use super::*;
    use nativeview_interop::traits::{PlatformOs, scoped_runtime_platform_os};
    use nativeview_style::{PlatformKind, scoped_runtime_platform_kind};

    #[test]
    fn editor_shortcut_modifier_resolves_from_runtime_platform() {
        {
            let _k = scoped_runtime_platform_kind(PlatformKind::Web);
            let _o = scoped_runtime_platform_os(PlatformOs::Web);
            assert_eq!(
                editor_shortcut_modifier(),
                EventFlags::MOD_META.union(EventFlags::MOD_CTRL)
            );
            assert_eq!(
                shortcut_letter("b", EventFlags::MOD_META),
                Some(('b', false))
            );
            assert_eq!(
                shortcut_letter("b", EventFlags::MOD_CTRL),
                Some(('b', false))
            );
        }
        {
            let _k = scoped_runtime_platform_kind(PlatformKind::Ios);
            let _o = scoped_runtime_platform_os(PlatformOs::Ios);
            assert_eq!(editor_shortcut_modifier(), EventFlags::MOD_META);
            assert_eq!(
                shortcut_letter("b", EventFlags::MOD_META),
                Some(('b', false))
            );
            assert_eq!(shortcut_letter("b", EventFlags::MOD_CTRL), None);
        }
        {
            let _k = scoped_runtime_platform_kind(PlatformKind::Macos);
            let _o = scoped_runtime_platform_os(PlatformOs::MacOs);
            assert_eq!(editor_shortcut_modifier(), EventFlags::MOD_META);
        }
        {
            let _k = scoped_runtime_platform_kind(PlatformKind::Windows);
            let _o = scoped_runtime_platform_os(PlatformOs::Windows);
            assert_eq!(editor_shortcut_modifier(), EventFlags::MOD_CTRL);
            assert_eq!(
                shortcut_letter("b", EventFlags::MOD_CTRL),
                Some(('b', false))
            );
            assert_eq!(shortcut_letter("b", EventFlags::MOD_META), None);
        }
        {
            let _k = scoped_runtime_platform_kind(PlatformKind::Linux);
            let _o = scoped_runtime_platform_os(PlatformOs::Linux);
            assert_eq!(editor_shortcut_modifier(), EventFlags::MOD_CTRL);
        }
    }
}
