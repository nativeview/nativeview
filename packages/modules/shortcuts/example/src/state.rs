//! Canonical shortcut specs, workspace items, and formatting helpers for the shortcuts showcase.

use nativeview_shortcuts::{
    ModFlags, NamedShortcutKey, PhysicalKeyCode, PlatformKeyStyle, ShortcutSpec,
};

/// Sample workspace items navigable via `J` / `K` single-key shortcuts.
pub const ITEMS: [&str; 4] = [
    "01. Engine Architecture",
    "02. Word-Table ABI Spec",
    "03. Zero-Alloc Input Chain",
    "04. Cross-Platform Host Parity",
];

/// Logical showcase action triggered by a declarative shortcut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShowcaseAction {
    TogglePalette,
    Save,
    NextItem,
    PrevItem,
    ToggleHelp,
    ClosePalette,
    RunCommand,
}

/// `Primary+K` (`⌘K` / `Ctrl+K`) — allowed inside text inputs; toggles Command Palette.
#[must_use]
pub const fn spec_toggle_palette() -> ShortcutSpec {
    ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK).allow_in_text_input()
}

/// `Primary+S` (`⌘S` / `Ctrl+S`) — allowed inside text inputs; suppresses browser Save dialog.
#[must_use]
pub const fn spec_save() -> ShortcutSpec {
    ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyS).allow_in_text_input()
}

/// `J` — moves selection down (blocked while focused inside a text input or behind modal barrier).
#[must_use]
pub const fn spec_next_item() -> ShortcutSpec {
    ShortcutSpec::physical(ModFlags::NONE, PhysicalKeyCode::KeyJ)
}

/// `K` — moves selection up (blocked while focused inside a text input or behind modal barrier).
#[must_use]
pub const fn spec_prev_item() -> ShortcutSpec {
    ShortcutSpec::physical(ModFlags::NONE, PhysicalKeyCode::KeyK)
}

/// `Shift+/` (`?`) — toggles the shortcut legend.
#[must_use]
pub const fn spec_toggle_help() -> ShortcutSpec {
    ShortcutSpec::physical(ModFlags::SHIFT, PhysicalKeyCode::Slash)
}

/// `Escape` — closes the open Command Palette modal scope.
#[must_use]
pub const fn spec_close_palette() -> ShortcutSpec {
    ShortcutSpec::named(ModFlags::NONE, NamedShortcutKey::Escape).allow_in_text_input()
}

/// `Primary+Enter` — runs the active Command Palette command.
#[must_use]
pub const fn spec_run_command() -> ShortcutSpec {
    ShortcutSpec::named(ModFlags::PRIMARY, NamedShortcutKey::Enter).allow_in_text_input()
}

/// Formats `spec` into a human-readable platform shortcut badge (`⌘K` vs `Ctrl+K`).
#[must_use]
pub fn format_hint(spec: ShortcutSpec, style: PlatformKeyStyle) -> String {
    let mut out = String::new();
    spec.format_into(style, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use nativeview_shortcuts::{PlatformKeyStyle, ShortcutInput, ShortcutRegistry};

    use super::*;

    #[test]
    fn specs_format_for_apple_and_standard_platforms() {
        assert_eq!(format_hint(spec_toggle_palette(), PlatformKeyStyle::Apple), "⌘K");
        assert_eq!(format_hint(spec_toggle_palette(), PlatformKeyStyle::Standard), "Ctrl+K");
        assert_eq!(format_hint(spec_save(), PlatformKeyStyle::Apple), "⌘S");
        assert_eq!(format_hint(spec_save(), PlatformKeyStyle::Standard), "Ctrl+S");
        assert_eq!(format_hint(spec_next_item(), PlatformKeyStyle::Apple), "J");
    }

    #[test]
    fn modal_barrier_blocks_lower_scope_navigation_and_text_input_policy_applies() {
        let mut reg = ShortcutRegistry::new();
        let global = reg.push_scope(0, true, false);
        let save_id = reg.register(global, spec_save());
        let next_id = reg.register(global, spec_next_item());

        // Inside text input: Primary+S fires, bare J is suppressed.
        let save_in_text = ShortcutInput {
            key: "s",
            code: "KeyS",
            meta: true,
            in_text_input: true,
            ..ShortcutInput::default()
        };
        assert_eq!(reg.resolve(&save_in_text, PlatformKeyStyle::Apple), Some(save_id));

        let j_in_text = ShortcutInput {
            key: "j",
            code: "KeyJ",
            in_text_input: true,
            ..ShortcutInput::default()
        };
        assert_eq!(reg.resolve(&j_in_text, PlatformKeyStyle::Apple), None);

        // Outside text input: bare J fires when palette barrier is inactive.
        let j_global = ShortcutInput {
            key: "j",
            code: "KeyJ",
            ..ShortcutInput::default()
        };
        assert_eq!(reg.resolve(&j_global, PlatformKeyStyle::Apple), Some(next_id));

        // Active modal barrier (priority 100) blocks lower-priority bare J while allowing Escape.
        let modal = reg.push_scope(100, true, true);
        let esc_id = reg.register(modal, spec_close_palette());
        assert_eq!(reg.resolve(&j_global, PlatformKeyStyle::Apple), None);

        let esc = ShortcutInput {
            key: "Escape",
            code: "Escape",
            ..ShortcutInput::default()
        };
        assert_eq!(reg.resolve(&esc, PlatformKeyStyle::Apple), Some(esc_id));
    }
}
