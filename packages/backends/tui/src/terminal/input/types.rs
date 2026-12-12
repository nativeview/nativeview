//! Public input event and modifier types produced by [`super::VtInputDecoder`].

use nativeview_abi::{ColorScheme, EventFlags};

/// Bitmask of keyboard/mouse modifiers.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct KeyMods(pub u8);

impl KeyMods {
    /// No modifiers active.
    pub const NONE: Self = Self(0);
    /// Shift modifier.
    pub const SHIFT: Self = Self(1 << 0);
    /// Alt / Option modifier.
    pub const ALT: Self = Self(1 << 1);
    /// Control modifier.
    pub const CTRL: Self = Self(1 << 2);
    /// Super / Command / Meta modifier.
    pub const SUPER: Self = Self(1 << 3);

    /// Returns `true` when every bit in `flag` is set.
    #[inline]
    pub const fn contains(self, flag: Self) -> bool {
        (self.0 & flag.0) == flag.0
    }

    /// Combines two modifier bitmasks.
    #[inline]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Decodes a VT/Kitty `1 + bitmask` modifier parameter (`1=none, 2=Shift, 3=Alt, 5=Ctrl, 9=Super`).
    pub const fn from_vt_param(param: i64) -> Self {
        if param <= 1 {
            return Self::NONE;
        }
        let bits = (param - 1) as u8;
        Self(bits & 0x0F)
    }

    /// Converts terminal modifiers into Native View ABI [`EventFlags`].
    pub const fn to_event_flags(self, repeat: bool) -> EventFlags {
        EventFlags::from_modifiers(
            self.contains(Self::SUPER),
            self.contains(Self::CTRL),
            self.contains(Self::SHIFT),
            self.contains(Self::ALT),
            repeat,
        )
    }
}

/// Key event phase (Kitty keyboard progressive enhancement reports press/repeat/release; legacy
/// terminals emit `Press`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyPhase {
    /// Initial key press.
    Press,
    /// Auto-repeated key press while held.
    Repeat,
    /// Key release (Kitty keyboard protocol).
    Release,
}

/// Decoded SGR mouse event kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseKind {
    /// Mouse button pressed.
    Down,
    /// Mouse button released.
    Up,
    /// Pointer moved with no button held.
    Move,
    /// Pointer moved while holding a button.
    Drag,
    /// Mouse wheel scrolled up.
    ScrollUp,
    /// Mouse wheel scrolled down.
    ScrollDown,
    /// Mouse wheel scrolled left.
    ScrollLeft,
    /// Mouse wheel scrolled right.
    ScrollRight,
}

/// Decoded terminal capability probe reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeReply {
    /// Primary Device Attributes (`CSI ? ... c`).
    Da1(Vec<u16>),
    /// Secondary Device Attributes (`CSI > p1 ; p2 ; p3 c`).
    Da2 {
        /// Terminal type code.
        p1: u16,
        /// Firmware/version parameter.
        p2: u16,
        /// ROM cartridge / extra parameter.
        p3: u16,
    },
    /// `XTVERSION` (`DCS > | ... ST`).
    XtVersion(String),
    /// `DECRPM` reply to `DECRQM` (`CSI ? mode ; status $ y`).
    Decrqm {
        /// Queried DEC private mode number.
        mode: u16,
        /// DECRPM status code (`1..=3` = supported).
        status: u16,
    },
    /// Cell pixel size (`CSI 6 ; height ; width t`).
    CellPixels {
        /// Cell height in pixels.
        height: u16,
        /// Cell width in pixels.
        width: u16,
    },
    /// Window text-area pixel size (`CSI 4 ; height ; width t`, reply to `CSI 14 t`).
    WindowPixels {
        /// Window height in pixels.
        height: u16,
        /// Window width in pixels.
        width: u16,
    },
    /// Kitty keyboard flags query reply (`CSI ? flags u`).
    KittyKeyboardFlags(u16),
    /// Kitty graphics protocol `a=q` query acknowledged with `OK` (`APC G...;OK ST`).
    KittyGraphicsOk,
    /// OSC 10 (fg) or OSC 11 (bg) terminal color reply.
    OscColor {
        /// OSC index (`10` foreground, `11` background).
        index: u8,
        /// Red channel (`0..=255`).
        r: u8,
        /// Green channel (`0..=255`).
        g: u8,
        /// Blue channel (`0..=255`).
        b: u8,
    },
}

/// Normalized terminal input event produced by [`super::VtInputDecoder`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalInput {
    /// Decoded keyboard event.
    Key {
        /// W3C `KeyboardEvent.key` string.
        key: String,
        /// W3C `KeyboardEvent.code` string.
        code: String,
        /// Active modifier bitmask.
        mods: KeyMods,
        /// Press, repeat, or release phase.
        phase: KeyPhase,
    },
    /// Decoded SGR mouse event.
    Mouse {
        /// 0-indexed column.
        col: u16,
        /// 0-indexed row.
        row: u16,
        /// SGR mouse button index (`0=left, 1=middle, 2=right, 4..=7=extra buttons 8..11`).
        button: u8,
        /// Mouse action kind.
        kind: MouseKind,
        /// Active modifier bitmask.
        mods: KeyMods,
    },
    /// Terminal focus gained (`true`) or lost (`false`).
    Focus(bool),
    /// Bracketed paste payload.
    Paste(String),
    /// OSC 52 selection data reply (`ESC ] 52 ; <target> ; <base64> ST`).
    Osc52 {
        /// Target buffer token (e.g. `"c"`, `"p"`, or `""`).
        target: String,
        /// Raw base64 payload (empty string when cleared).
        payload: String,
    },
    /// DEC mode 2031 color-scheme DSR report (`CSI ? 997 ; 1 n` dark / `CSI ? 997 ; 2 n` light).
    ColorScheme(ColorScheme),
    /// Terminal capability probe reply.
    Probe(ProbeReply),
}
