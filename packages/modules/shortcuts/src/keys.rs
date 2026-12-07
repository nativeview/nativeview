//! Modifier flags, platform key styling, and canonical W3C physical/named shortcut keys.
//!
//! All lookup tables are static and zero-allocation; enum discriminants use `#[derive(nativeview_abi::ReprEnum)]`
//! with zero manual integer-to-enum converters (`[INV:no-manual-repr-enum-converters]`).

use nativeview_abi::define_bitflags;

define_bitflags! {
    /// Portable keyboard modifier mask packed into 5 bits (`0..5`).
    #[derive(Default)]
    pub struct ModFlags(u8) {
        /// Platform primary command modifier (`Meta` on macOS/iOS, `Ctrl` elsewhere).
        const PRIMARY = 1 << 0;
        /// Explicit `Control` key.
        const CTRL = 1 << 1;
        /// Explicit `Meta` / `Command` / `Super` key.
        const META = 1 << 2;
        /// Explicit `Shift` key.
        const SHIFT = 1 << 3;
        /// Explicit `Alt` / `Option` key.
        const ALT = 1 << 4;
    }
}

/// Resolved concrete modifier state for a given [`PlatformKeyStyle`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct ResolvedMods {
    /// Whether `Control` must be pressed.
    pub ctrl: bool,
    /// Whether `Meta` (`Command` / `Super`) must be pressed.
    pub meta: bool,
    /// Whether `Shift` must be pressed.
    pub shift: bool,
    /// Whether `Alt` / `Option` must be pressed.
    pub alt: bool,
}

impl ModFlags {
    /// Bitmask of all defined modifier flags (bits `0..5`).
    pub const VALID_MASK: u8 = 0b0001_1111;

    /// Returns `true` when `bits` sets no reserved bits outside [`Self::VALID_MASK`].
    #[inline(always)]
    pub const fn is_valid_bits(bits: u8) -> bool {
        (bits & !Self::VALID_MASK) == 0
    }

    /// Expands [`ModFlags::PRIMARY`] for `platform` into concrete `(ctrl, meta, shift, alt)`.
    #[inline]
    pub const fn resolve_for_platform(self, platform: PlatformKeyStyle) -> ResolvedMods {
        let primary = self.contains(Self::PRIMARY);
        ResolvedMods {
            ctrl: self.contains(Self::CTRL)
                || (primary && matches!(platform, PlatformKeyStyle::Standard)),
            meta: self.contains(Self::META)
                || (primary && matches!(platform, PlatformKeyStyle::Apple)),
            shift: self.contains(Self::SHIFT),
            alt: self.contains(Self::ALT),
        }
    }
}

/// Platform convention for [`ModFlags::PRIMARY`] and [`crate::ShortcutSpec::format_into`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, nativeview_abi::ReprEnum)]
pub enum PlatformKeyStyle {
    /// macOS / iOS (`PRIMARY == Meta`, glyphs `⌘⇧⌥⌃`).
    Apple = 0,
    /// Windows / Linux / Android (`PRIMARY == Ctrl`, labels `Ctrl+Shift+Alt+`).
    Standard = 1,
}

impl PlatformKeyStyle {
    /// Compile-time default style for native builds (Web hosts override at runtime via `navigator`).
    #[inline]
    pub const fn current_compile_target() -> Self {
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        {
            Self::Apple
        }
        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        {
            Self::Standard
        }
    }

    /// Detects the current host's [`PlatformKeyStyle`] for native builds (`Apple` on macOS/iOS,
    /// `Standard` elsewhere). Browser hosts should pass `navigator.platform` + `navigator.userAgent`
    /// to [`Self::from_browser_strings`].
    #[inline]
    pub const fn detect_current() -> Self {
        Self::current_compile_target()
    }

    /// Zero-allocation runtime classification from `navigator.platform` + `navigator.userAgent`.
    #[inline]
    pub fn from_browser_strings(platform: &str, user_agent: &str) -> Self {
        let contains_ci = |haystack: &str, needle: &[u8]| {
            haystack
                .as_bytes()
                .windows(needle.len())
                .any(|w| w.eq_ignore_ascii_case(needle))
        };
        let is_apple = |s: &str| {
            contains_ci(s, b"mac")
                || contains_ci(s, b"iphone")
                || contains_ci(s, b"ipad")
                || contains_ci(s, b"ipod")
        };
        if is_apple(platform) || is_apple(user_agent) {
            Self::Apple
        } else {
            Self::Standard
        }
    }
}

/// Discriminant for how a [`crate::PackedShortcutRule`] matches a `KeyDown` event.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, nativeview_abi::ReprEnum)]
pub enum KeyMatchKind {
    /// Layout-aware character match against `ev.key` (e.g. `?`, `[`, `]`, `Cmd+Z` on AZERTY/QWERTZ).
    LogicalChar = 0,
    /// Named W3C `KeyboardEvent.key` match (e.g. `Escape`, `Enter`, `ArrowDown`, `F5`).
    NamedKey = 1,
    /// Layout-independent W3C `KeyboardEvent.code` match (e.g. `KeyK` on Cyrillic/Greek).
    PhysicalCode = 2,
}

/// Canonical W3C `KeyboardEvent.code` physical key positions (`#[repr(u8)]`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, nativeview_abi::ReprEnum)]
pub enum PhysicalKeyCode {
    /// Unassigned / no physical key.
    #[default]
    None = 0,
    /// Physical `KeyA` key.
    KeyA = 1,
    /// Physical `KeyB` key.
    KeyB = 2,
    /// Physical `KeyC` key.
    KeyC = 3,
    /// Physical `KeyD` key.
    KeyD = 4,
    /// Physical `KeyE` key.
    KeyE = 5,
    /// Physical `KeyF` key.
    KeyF = 6,
    /// Physical `KeyG` key.
    KeyG = 7,
    /// Physical `KeyH` key.
    KeyH = 8,
    /// Physical `KeyI` key.
    KeyI = 9,
    /// Physical `KeyJ` key.
    KeyJ = 10,
    /// Physical `KeyK` key.
    KeyK = 11,
    /// Physical `KeyL` key.
    KeyL = 12,
    /// Physical `KeyM` key.
    KeyM = 13,
    /// Physical `KeyN` key.
    KeyN = 14,
    /// Physical `KeyO` key.
    KeyO = 15,
    /// Physical `KeyP` key.
    KeyP = 16,
    /// Physical `KeyQ` key.
    KeyQ = 17,
    /// Physical `KeyR` key.
    KeyR = 18,
    /// Physical `KeyS` key.
    KeyS = 19,
    /// Physical `KeyT` key.
    KeyT = 20,
    /// Physical `KeyU` key.
    KeyU = 21,
    /// Physical `KeyV` key.
    KeyV = 22,
    /// Physical `KeyW` key.
    KeyW = 23,
    /// Physical `KeyX` key.
    KeyX = 24,
    /// Physical `KeyY` key.
    KeyY = 25,
    /// Physical `KeyZ` key.
    KeyZ = 26,
    /// Top-row `Digit0` key.
    Digit0 = 27,
    /// Top-row `Digit1` key.
    Digit1 = 28,
    /// Top-row `Digit2` key.
    Digit2 = 29,
    /// Top-row `Digit3` key.
    Digit3 = 30,
    /// Top-row `Digit4` key.
    Digit4 = 31,
    /// Top-row `Digit5` key.
    Digit5 = 32,
    /// Top-row `Digit6` key.
    Digit6 = 33,
    /// Top-row `Digit7` key.
    Digit7 = 34,
    /// Top-row `Digit8` key.
    Digit8 = 35,
    /// Top-row `Digit9` key.
    Digit9 = 36,
    /// `Minus` (`-`) key.
    Minus = 37,
    /// `Equal` (`=`) key.
    Equal = 38,
    /// `BracketLeft` (`[`) key.
    BracketLeft = 39,
    /// `BracketRight` (`]`) key.
    BracketRight = 40,
    /// `Backslash` (`\`) key.
    Backslash = 41,
    /// `Semicolon` (`;`) key.
    Semicolon = 42,
    /// `Quote` (`'`) key.
    Quote = 43,
    /// `Backquote` (`` ` ``) key.
    Backquote = 44,
    /// `Comma` (`,`) key.
    Comma = 45,
    /// `Period` (`.`) key.
    Period = 46,
    /// `Slash` (`/`) key.
    Slash = 47,
    /// ISO `IntlBackslash` key.
    IntlBackslash = 48,
    /// Spacebar (`Space`) key.
    Space = 49,
    /// Main `Enter` / `Return` key.
    Enter = 50,
    /// `Escape` key.
    Escape = 51,
    /// `Tab` key.
    Tab = 52,
    /// `Backspace` key.
    Backspace = 53,
    /// Forward `Delete` key.
    Delete = 54,
    /// `Home` navigation key.
    Home = 55,
    /// `End` navigation key.
    End = 56,
    /// `PageUp` navigation key.
    PageUp = 57,
    /// `PageDown` navigation key.
    PageDown = 58,
    /// `ArrowUp` cursor key.
    ArrowUp = 59,
    /// `ArrowDown` cursor key.
    ArrowDown = 60,
    /// `ArrowLeft` cursor key.
    ArrowLeft = 61,
    /// `ArrowRight` cursor key.
    ArrowRight = 62,
    /// Function key `F1`.
    F1 = 63,
    /// Function key `F2`.
    F2 = 64,
    /// Function key `F3`.
    F3 = 65,
    /// Function key `F4`.
    F4 = 66,
    /// Function key `F5`.
    F5 = 67,
    /// Function key `F6`.
    F6 = 68,
    /// Function key `F7`.
    F7 = 69,
    /// Function key `F8`.
    F8 = 70,
    /// Function key `F9`.
    F9 = 71,
    /// Function key `F10`.
    F10 = 72,
    /// Function key `F11`.
    F11 = 73,
    /// Function key `F12`.
    F12 = 74,
    /// Numeric keypad `0` key.
    Numpad0 = 75,
    /// Numeric keypad `1` key.
    Numpad1 = 76,
    /// Numeric keypad `2` key.
    Numpad2 = 77,
    /// Numeric keypad `3` key.
    Numpad3 = 78,
    /// Numeric keypad `4` key.
    Numpad4 = 79,
    /// Numeric keypad `5` key.
    Numpad5 = 80,
    /// Numeric keypad `6` key.
    Numpad6 = 81,
    /// Numeric keypad `7` key.
    Numpad7 = 82,
    /// Numeric keypad `8` key.
    Numpad8 = 83,
    /// Numeric keypad `9` key.
    Numpad9 = 84,
    /// Numeric keypad `Enter` key.
    NumpadEnter = 85,
    /// Numeric keypad `+` key.
    NumpadAdd = 86,
    /// Numeric keypad `-` key.
    NumpadSubtract = 87,
}

const PHYSICAL_KEY_META: [(PhysicalKeyCode, &str, &str); 88] = [
    (PhysicalKeyCode::None, "", ""),
    (PhysicalKeyCode::KeyA, "KeyA", "A"),
    (PhysicalKeyCode::KeyB, "KeyB", "B"),
    (PhysicalKeyCode::KeyC, "KeyC", "C"),
    (PhysicalKeyCode::KeyD, "KeyD", "D"),
    (PhysicalKeyCode::KeyE, "KeyE", "E"),
    (PhysicalKeyCode::KeyF, "KeyF", "F"),
    (PhysicalKeyCode::KeyG, "KeyG", "G"),
    (PhysicalKeyCode::KeyH, "KeyH", "H"),
    (PhysicalKeyCode::KeyI, "KeyI", "I"),
    (PhysicalKeyCode::KeyJ, "KeyJ", "J"),
    (PhysicalKeyCode::KeyK, "KeyK", "K"),
    (PhysicalKeyCode::KeyL, "KeyL", "L"),
    (PhysicalKeyCode::KeyM, "KeyM", "M"),
    (PhysicalKeyCode::KeyN, "KeyN", "N"),
    (PhysicalKeyCode::KeyO, "KeyO", "O"),
    (PhysicalKeyCode::KeyP, "KeyP", "P"),
    (PhysicalKeyCode::KeyQ, "KeyQ", "Q"),
    (PhysicalKeyCode::KeyR, "KeyR", "R"),
    (PhysicalKeyCode::KeyS, "KeyS", "S"),
    (PhysicalKeyCode::KeyT, "KeyT", "T"),
    (PhysicalKeyCode::KeyU, "KeyU", "U"),
    (PhysicalKeyCode::KeyV, "KeyV", "V"),
    (PhysicalKeyCode::KeyW, "KeyW", "W"),
    (PhysicalKeyCode::KeyX, "KeyX", "X"),
    (PhysicalKeyCode::KeyY, "KeyY", "Y"),
    (PhysicalKeyCode::KeyZ, "KeyZ", "Z"),
    (PhysicalKeyCode::Digit0, "Digit0", "0"),
    (PhysicalKeyCode::Digit1, "Digit1", "1"),
    (PhysicalKeyCode::Digit2, "Digit2", "2"),
    (PhysicalKeyCode::Digit3, "Digit3", "3"),
    (PhysicalKeyCode::Digit4, "Digit4", "4"),
    (PhysicalKeyCode::Digit5, "Digit5", "5"),
    (PhysicalKeyCode::Digit6, "Digit6", "6"),
    (PhysicalKeyCode::Digit7, "Digit7", "7"),
    (PhysicalKeyCode::Digit8, "Digit8", "8"),
    (PhysicalKeyCode::Digit9, "Digit9", "9"),
    (PhysicalKeyCode::Minus, "Minus", "-"),
    (PhysicalKeyCode::Equal, "Equal", "="),
    (PhysicalKeyCode::BracketLeft, "BracketLeft", "["),
    (PhysicalKeyCode::BracketRight, "BracketRight", "]"),
    (PhysicalKeyCode::Backslash, "Backslash", "\\"),
    (PhysicalKeyCode::Semicolon, "Semicolon", ";"),
    (PhysicalKeyCode::Quote, "Quote", "'"),
    (PhysicalKeyCode::Backquote, "Backquote", "`"),
    (PhysicalKeyCode::Comma, "Comma", ","),
    (PhysicalKeyCode::Period, "Period", "."),
    (PhysicalKeyCode::Slash, "Slash", "/"),
    (PhysicalKeyCode::IntlBackslash, "IntlBackslash", "\\"),
    (PhysicalKeyCode::Space, "Space", "Space"),
    (PhysicalKeyCode::Enter, "Enter", "Enter"),
    (PhysicalKeyCode::Escape, "Escape", "Esc"),
    (PhysicalKeyCode::Tab, "Tab", "Tab"),
    (PhysicalKeyCode::Backspace, "Backspace", "Backspace"),
    (PhysicalKeyCode::Delete, "Delete", "Del"),
    (PhysicalKeyCode::Home, "Home", "Home"),
    (PhysicalKeyCode::End, "End", "End"),
    (PhysicalKeyCode::PageUp, "PageUp", "PgUp"),
    (PhysicalKeyCode::PageDown, "PageDown", "PgDn"),
    (PhysicalKeyCode::ArrowUp, "ArrowUp", "↑"),
    (PhysicalKeyCode::ArrowDown, "ArrowDown", "↓"),
    (PhysicalKeyCode::ArrowLeft, "ArrowLeft", "←"),
    (PhysicalKeyCode::ArrowRight, "ArrowRight", "→"),
    (PhysicalKeyCode::F1, "F1", "F1"),
    (PhysicalKeyCode::F2, "F2", "F2"),
    (PhysicalKeyCode::F3, "F3", "F3"),
    (PhysicalKeyCode::F4, "F4", "F4"),
    (PhysicalKeyCode::F5, "F5", "F5"),
    (PhysicalKeyCode::F6, "F6", "F6"),
    (PhysicalKeyCode::F7, "F7", "F7"),
    (PhysicalKeyCode::F8, "F8", "F8"),
    (PhysicalKeyCode::F9, "F9", "F9"),
    (PhysicalKeyCode::F10, "F10", "F10"),
    (PhysicalKeyCode::F11, "F11", "F11"),
    (PhysicalKeyCode::F12, "F12", "F12"),
    (PhysicalKeyCode::Numpad0, "Numpad0", "Num0"),
    (PhysicalKeyCode::Numpad1, "Numpad1", "Num1"),
    (PhysicalKeyCode::Numpad2, "Numpad2", "Num2"),
    (PhysicalKeyCode::Numpad3, "Numpad3", "Num3"),
    (PhysicalKeyCode::Numpad4, "Numpad4", "Num4"),
    (PhysicalKeyCode::Numpad5, "Numpad5", "Num5"),
    (PhysicalKeyCode::Numpad6, "Numpad6", "Num6"),
    (PhysicalKeyCode::Numpad7, "Numpad7", "Num7"),
    (PhysicalKeyCode::Numpad8, "Numpad8", "Num8"),
    (PhysicalKeyCode::Numpad9, "Numpad9", "Num9"),
    (PhysicalKeyCode::NumpadEnter, "NumpadEnter", "Enter"),
    (PhysicalKeyCode::NumpadAdd, "NumpadAdd", "+"),
    (PhysicalKeyCode::NumpadSubtract, "NumpadSubtract", "-"),
];

const _: () = {
    assert!(PHYSICAL_KEY_META.len() == PhysicalKeyCode::COUNT);
    let mut i = 0;
    while i < PHYSICAL_KEY_META.len() {
        assert!(PHYSICAL_KEY_META[i].0.as_u8() as usize == i);
        i += 1;
    }
};

impl PhysicalKeyCode {
    /// Parses a W3C `KeyboardEvent.code` string (e.g. `"KeyK"`, `"Digit1"`, `"BracketLeft"`).
    /// Returns `None` for empty or unrecognized strings. Zero allocations.
    #[inline]
    pub fn from_code_str(code: &str) -> Option<Self> {
        let bytes = code.as_bytes();
        // Fast path for the most common codes (`KeyA`..`KeyZ`, `Digit0`..`Digit9`).
        if bytes.len() == 4 && &bytes[..3] == b"Key" {
            let b = bytes[3];
            if b.is_ascii_uppercase() {
                return Self::try_from_u8(1 + (b - b'A'));
            }
            return None;
        }
        if bytes.len() == 6 && &bytes[..5] == b"Digit" {
            let b = bytes[5];
            if b.is_ascii_digit() {
                return Self::try_from_u8(27 + (b - b'0'));
            }
            return None;
        }
        if bytes.is_empty() {
            return None;
        }
        for &(variant, name, _) in &PHYSICAL_KEY_META[37..] {
            if name == code {
                return Some(variant);
            }
        }
        None
    }

    /// Canonical W3C `KeyboardEvent.code` string (empty for [`Self::None`]).
    #[inline(always)]
    pub const fn as_code_str(self) -> &'static str {
        PHYSICAL_KEY_META[self.as_u8() as usize].1
    }

    /// Human-readable short keycap label for shortcut hints (e.g. `"K"`, `"Esc"`, `"↑"`).
    #[inline(always)]
    pub const fn display_label(self) -> &'static str {
        PHYSICAL_KEY_META[self.as_u8() as usize].2
    }

    /// Fallback mapping from a single ASCII character when a host emits an empty `code` string
    /// (e.g. synthetic test events or mobile virtual keyboards).
    #[inline]
    pub const fn from_ascii_fallback(ch: char) -> Option<Self> {
        if !ch.is_ascii() {
            return None;
        }
        let b = ch as u8;
        if b.is_ascii_alphabetic() {
            let idx = 1 + (b.to_ascii_lowercase() - b'a');
            return Self::try_from_u8(idx);
        }
        if b.is_ascii_digit() {
            let idx = 27 + (b - b'0');
            return Self::try_from_u8(idx);
        }
        match b {
            b'-' | b'_' => Some(Self::Minus),
            b'=' | b'+' => Some(Self::Equal),
            b'[' | b'{' => Some(Self::BracketLeft),
            b']' | b'}' => Some(Self::BracketRight),
            b'\\' | b'|' => Some(Self::Backslash),
            b';' | b':' => Some(Self::Semicolon),
            b'\'' | b'"' => Some(Self::Quote),
            b'`' | b'~' => Some(Self::Backquote),
            b',' | b'<' => Some(Self::Comma),
            b'.' | b'>' => Some(Self::Period),
            b'/' | b'?' => Some(Self::Slash),
            b' ' => Some(Self::Space),
            _ => None,
        }
    }
}

/// Canonical named W3C `KeyboardEvent.key` values (`#[repr(u8)]`, starting at `1`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, nativeview_abi::ReprEnum)]
pub enum NamedShortcutKey {
    /// `Enter` / `Return` key.
    Enter = 1,
    /// `Escape` (`Esc`) key.
    Escape = 2,
    /// `Space` key.
    Space = 3,
    /// `Tab` key.
    Tab = 4,
    /// `Backspace` key.
    Backspace = 5,
    /// Forward `Delete` (`Del`) key.
    Delete = 6,
    /// `ArrowUp` key.
    ArrowUp = 7,
    /// `ArrowDown` key.
    ArrowDown = 8,
    /// `ArrowLeft` key.
    ArrowLeft = 9,
    /// `ArrowRight` key.
    ArrowRight = 10,
    /// `Home` key.
    Home = 11,
    /// `End` key.
    End = 12,
    /// `PageUp` key.
    PageUp = 13,
    /// `PageDown` key.
    PageDown = 14,
    /// Function key `F1`.
    F1 = 15,
    /// Function key `F2`.
    F2 = 16,
    /// Function key `F3`.
    F3 = 17,
    /// Function key `F4`.
    F4 = 18,
    /// Function key `F5`.
    F5 = 19,
    /// Function key `F6`.
    F6 = 20,
    /// Function key `F7`.
    F7 = 21,
    /// Function key `F8`.
    F8 = 22,
    /// Function key `F9`.
    F9 = 23,
    /// Function key `F10`.
    F10 = 24,
    /// Function key `F11`.
    F11 = 25,
    /// Function key `F12`.
    F12 = 26,
}

const NAMED_KEY_META: [(NamedShortcutKey, &[&str], &str, &str); 26] = [
    (NamedShortcutKey::Enter, &["Enter"], "↩", "Enter"),
    (NamedShortcutKey::Escape, &["Escape", "Esc"], "⎋", "Esc"),
    (NamedShortcutKey::Space, &[" ", "Space", "Spacebar"], "Space", "Space"),
    (NamedShortcutKey::Tab, &["Tab"], "⇥", "Tab"),
    (NamedShortcutKey::Backspace, &["Backspace"], "⌫", "Backspace"),
    (NamedShortcutKey::Delete, &["Delete", "Del"], "⌦", "Del"),
    (NamedShortcutKey::ArrowUp, &["ArrowUp"], "↑", "↑"),
    (NamedShortcutKey::ArrowDown, &["ArrowDown"], "↓", "↓"),
    (NamedShortcutKey::ArrowLeft, &["ArrowLeft"], "←", "←"),
    (NamedShortcutKey::ArrowRight, &["ArrowRight"], "→", "→"),
    (NamedShortcutKey::Home, &["Home"], "↖", "Home"),
    (NamedShortcutKey::End, &["End"], "↘", "End"),
    (NamedShortcutKey::PageUp, &["PageUp"], "⇞", "PgUp"),
    (NamedShortcutKey::PageDown, &["PageDown"], "⇟", "PgDn"),
    (NamedShortcutKey::F1, &["F1"], "F1", "F1"),
    (NamedShortcutKey::F2, &["F2"], "F2", "F2"),
    (NamedShortcutKey::F3, &["F3"], "F3", "F3"),
    (NamedShortcutKey::F4, &["F4"], "F4", "F4"),
    (NamedShortcutKey::F5, &["F5"], "F5", "F5"),
    (NamedShortcutKey::F6, &["F6"], "F6", "F6"),
    (NamedShortcutKey::F7, &["F7"], "F7", "F7"),
    (NamedShortcutKey::F8, &["F8"], "F8", "F8"),
    (NamedShortcutKey::F9, &["F9"], "F9", "F9"),
    (NamedShortcutKey::F10, &["F10"], "F10", "F10"),
    (NamedShortcutKey::F11, &["F11"], "F11", "F11"),
    (NamedShortcutKey::F12, &["F12"], "F12", "F12"),
];

const _: () = {
    assert!(NAMED_KEY_META.len() == NamedShortcutKey::COUNT);
    let mut i = 0;
    while i < NAMED_KEY_META.len() {
        assert!(NAMED_KEY_META[i].0.as_u8() as usize == i + 1);
        assert!(!NAMED_KEY_META[i].1.is_empty());
        i += 1;
    }
};

impl NamedShortcutKey {
    /// Parses a W3C `KeyboardEvent.key` string with cross-browser alias normalization
    /// (`"Esc"` -> `Escape`, `"Space"`/`"Spacebar"`/`" "` -> `Space`, `"Del"` -> `Delete`).
    #[inline]
    pub fn from_key_str(key: &str) -> Option<Self> {
        for &(variant, names, _, _) in &NAMED_KEY_META {
            for &name in names {
                if name == key {
                    return Some(variant);
                }
            }
        }
        None
    }

    /// Canonical W3C `KeyboardEvent.key` string.
    #[inline(always)]
    pub const fn as_key_str(self) -> &'static str {
        NAMED_KEY_META[(self.as_u8() as usize) - 1].1[0]
    }

    /// Platform-formatted keycap label for shortcut hints.
    #[inline(always)]
    pub const fn display_label(self, platform: PlatformKeyStyle) -> &'static str {
        let entry = &NAMED_KEY_META[(self.as_u8() as usize) - 1];
        match platform {
            PlatformKeyStyle::Apple => entry.2,
            PlatformKeyStyle::Standard => entry.3,
        }
    }
}
