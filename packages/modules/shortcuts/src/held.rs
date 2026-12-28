//! Zero-allocation live held-modifier state tracker ([`HeldModifiersState`]) that updates from
//! `KeyDown` / `KeyUp` events and clears cleanly on window/surface blur so held `⌘`/`Ctrl`/`Alt`
//! shortcut hints never stick when switching windows.

use crate::keys::{ModFlags, PlatformKeyStyle};

/// Tracks currently held keyboard modifier keys as portable [`ModFlags`] (including
/// [`ModFlags::PRIMARY`] resolved for the active [`PlatformKeyStyle`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HeldModifiersState {
    flags: ModFlags,
}

impl HeldModifiersState {
    /// Creates a cleared [`HeldModifiersState`] (`ModFlags::EMPTY`).
    #[inline]
    pub const fn new() -> Self {
        Self {
            flags: ModFlags::EMPTY,
        }
    }

    /// Returns the currently held [`ModFlags`].
    #[inline]
    pub const fn flags(&self) -> ModFlags {
        self.flags
    }

    /// Returns `true` when every modifier bit in `required` is currently held.
    #[inline]
    pub const fn contains(&self, required: ModFlags) -> bool {
        self.flags.contains(required)
    }

    #[inline]
    fn from_booleans(
        meta: bool,
        ctrl: bool,
        shift: bool,
        alt: bool,
        platform: PlatformKeyStyle,
    ) -> ModFlags {
        let mut f = ModFlags::EMPTY;
        if meta {
            f = f.union(ModFlags::META);
        }
        if ctrl {
            f = f.union(ModFlags::CTRL);
        }
        if shift {
            f = f.union(ModFlags::SHIFT);
        }
        if alt {
            f = f.union(ModFlags::ALT);
        }
        let primary = match platform {
            PlatformKeyStyle::Apple => meta,
            PlatformKeyStyle::Standard => ctrl,
        };
        if primary {
            f = f.union(ModFlags::PRIMARY);
        }
        f
    }

    #[inline]
    fn key_modifier_bit(key: &str) -> ModFlags {
        match key {
            "Meta" | "Super" | "OS" => ModFlags::META,
            "Control" => ModFlags::CTRL,
            "Shift" => ModFlags::SHIFT,
            "Alt" | "AltGraph" => ModFlags::ALT,
            _ => ModFlags::EMPTY,
        }
    }

    /// Updates held modifiers on a `KeyDown` event. Returns `true` if [`Self::flags`] changed.
    #[inline]
    pub fn on_key_down(
        &mut self,
        key: &str,
        mut meta: bool,
        mut ctrl: bool,
        mut shift: bool,
        mut alt: bool,
        platform: PlatformKeyStyle,
    ) -> bool {
        let bit = Self::key_modifier_bit(key);
        if bit.contains(ModFlags::META) {
            meta = true;
        }
        if bit.contains(ModFlags::CTRL) {
            ctrl = true;
        }
        if bit.contains(ModFlags::SHIFT) {
            shift = true;
        }
        if bit.contains(ModFlags::ALT) {
            alt = true;
        }
        let next = Self::from_booleans(meta, ctrl, shift, alt, platform);
        let changed = next != self.flags;
        self.flags = next;
        changed
    }

    /// Updates held modifiers on a `KeyUp` event. Always clears the released modifier key even if
    /// the host still sets its modifier flag on the `KeyUp` event itself. Returns `true` if
    /// [`Self::flags`] changed.
    #[inline]
    pub fn on_key_up(
        &mut self,
        key: &str,
        mut meta: bool,
        mut ctrl: bool,
        mut shift: bool,
        mut alt: bool,
        platform: PlatformKeyStyle,
    ) -> bool {
        let bit = Self::key_modifier_bit(key);
        if bit.contains(ModFlags::META) {
            meta = false;
        }
        if bit.contains(ModFlags::CTRL) {
            ctrl = false;
        }
        if bit.contains(ModFlags::SHIFT) {
            shift = false;
        }
        if bit.contains(ModFlags::ALT) {
            alt = false;
        }
        let next = Self::from_booleans(meta, ctrl, shift, alt, platform);
        let changed = next != self.flags;
        self.flags = next;
        changed
    }

    /// Clears all held modifiers (call on window/surface `Blur` or focus loss). Returns `true` if
    /// any modifier was previously held.
    #[inline]
    pub fn on_blur(&mut self) -> bool {
        let changed = self.flags != ModFlags::EMPTY;
        self.flags = ModFlags::EMPTY;
        changed
    }
}
