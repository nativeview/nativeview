//! Zero-dependency, zero-allocation portable keyboard accelerator parser, OS formatter,
//! and live key-event matcher (`"CmdOrCtrl+Shift+P"` -> `"⌘⇧P"` on macOS, `"Ctrl+Shift+P"` elsewhere).

use core::fmt::{self, Write};

/// Target desktop platform controlling how `CmdOrCtrl` and modifier glyphs are formatted/matched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AcceleratorPlatform {
    MacOs,
    Windows,
    Linux,
}

impl AcceleratorPlatform {
    /// Returns the compile-time target platform (`MacOs`, `Windows`, or `Linux`).
    #[inline]
    pub const fn current() -> Self {
        #[cfg(target_os = "macos")]
        {
            Self::MacOs
        }
        #[cfg(target_os = "windows")]
        {
            Self::Windows
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            Self::Linux
        }
    }

    #[inline]
    pub const fn is_macos(self) -> bool {
        matches!(self, Self::MacOs)
    }
}

/// Packed modifier bitmask for a parsed [`Accelerator`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Modifiers(u8);

impl Modifiers {
    pub const NONE: Self = Self(0);
    pub const CTRL: Self = Self(1 << 0);
    pub const SHIFT: Self = Self(1 << 1);
    pub const ALT: Self = Self(1 << 2);
    pub const META: Self = Self(1 << 3);
    pub const CMD_OR_CTRL: Self = Self(1 << 4);

    #[inline]
    pub const fn from_bits(bits: u8) -> Self {
        Self(bits & 0x1F)
    }

    #[inline]
    pub const fn bits(self) -> u8 {
        self.0
    }

    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    #[inline]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Resolves `CMD_OR_CTRL` into concrete `(ctrl, shift, alt, meta)` booleans for `platform`.
    #[inline]
    pub const fn resolve(self, platform: AcceleratorPlatform) -> (bool, bool, bool, bool) {
        let cmd_or_ctrl = self.contains(Self::CMD_OR_CTRL);
        let ctrl = self.contains(Self::CTRL) || (cmd_or_ctrl && !platform.is_macos());
        let shift = self.contains(Self::SHIFT);
        let alt = self.contains(Self::ALT);
        let meta = self.contains(Self::META) || (cmd_or_ctrl && platform.is_macos());
        (ctrl, shift, alt, meta)
    }
}

/// Normalized primary key of a portable desktop [`Accelerator`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AcceleratorKey {
    /// Printable ASCII key normalized to uppercase for letters (`'A'..='Z'`, `'0'..='9'`, or punctuation).
    Ascii(u8),
    /// Function key `F1..=F24`.
    Function(u8),
    Enter,
    Escape,
    Tab,
    Space,
    Backspace,
    Delete,
    Insert,
    Home,
    End,
    PageUp,
    PageDown,
    Up,
    Down,
    Left,
    Right,
}

impl AcceleratorKey {
    /// Parses a key token without allocating.
    pub fn parse(token: &str) -> Option<Self> {
        let t = token.trim();
        if t.is_empty() {
            return None;
        }
        let b = t.as_bytes();
        if b.len() == 1 {
            let ch = b[0];
            if ch.is_ascii_alphanumeric() {
                return Some(Self::Ascii(ch.to_ascii_uppercase()));
            }
            if matches!(
                ch,
                b',' | b'.' | b'/' | b';' | b'\'' | b'[' | b']' | b'\\' | b'-' | b'=' | b'`' | b'+'
            ) {
                return Some(Self::Ascii(ch));
            }
            return None;
        }

        // Handle `"KeyA"`..`"KeyZ"` and `"Digit0"`..`"Digit9"` DOM `KeyboardEvent.code` forms.
        if b.len() == 4
            && b[..3].eq_ignore_ascii_case(b"Key")
            && b[3].is_ascii_alphabetic()
        {
            return Some(Self::Ascii(b[3].to_ascii_uppercase()));
        }
        if b.len() == 6
            && b[..5].eq_ignore_ascii_case(b"Digit")
            && b[5].is_ascii_digit()
        {
            return Some(Self::Ascii(b[5]));
        }

        // Function keys F1..=F24.
        if (b.len() == 2 || b.len() == 3)
            && (b[0] == b'F' || b[0] == b'f')
            && let Some(n) = parse_small_u8(&b[1..])
            && (1..=24).contains(&n)
        {
            return Some(Self::Function(n));
        }

        if t.eq_ignore_ascii_case("enter") || t.eq_ignore_ascii_case("return") {
            Some(Self::Enter)
        } else if t.eq_ignore_ascii_case("escape") || t.eq_ignore_ascii_case("esc") {
            Some(Self::Escape)
        } else if t.eq_ignore_ascii_case("tab") {
            Some(Self::Tab)
        } else if t.eq_ignore_ascii_case("space") || t.eq_ignore_ascii_case("spacebar") {
            Some(Self::Space)
        } else if t.eq_ignore_ascii_case("backspace") {
            Some(Self::Backspace)
        } else if t.eq_ignore_ascii_case("delete") || t.eq_ignore_ascii_case("del") {
            Some(Self::Delete)
        } else if t.eq_ignore_ascii_case("insert") || t.eq_ignore_ascii_case("ins") {
            Some(Self::Insert)
        } else if t.eq_ignore_ascii_case("home") {
            Some(Self::Home)
        } else if t.eq_ignore_ascii_case("end") {
            Some(Self::End)
        } else if t.eq_ignore_ascii_case("pageup") || t.eq_ignore_ascii_case("pgup") {
            Some(Self::PageUp)
        } else if t.eq_ignore_ascii_case("pagedown") || t.eq_ignore_ascii_case("pgdn") {
            Some(Self::PageDown)
        } else if t.eq_ignore_ascii_case("up") || t.eq_ignore_ascii_case("arrowup") {
            Some(Self::Up)
        } else if t.eq_ignore_ascii_case("down") || t.eq_ignore_ascii_case("arrowdown") {
            Some(Self::Down)
        } else if t.eq_ignore_ascii_case("left") || t.eq_ignore_ascii_case("arrowleft") {
            Some(Self::Left)
        } else if t.eq_ignore_ascii_case("right") || t.eq_ignore_ascii_case("arrowright") {
            Some(Self::Right)
        } else if t.eq_ignore_ascii_case("plus") {
            Some(Self::Ascii(b'+'))
        } else if t.eq_ignore_ascii_case("minus") {
            Some(Self::Ascii(b'-'))
        } else if t.eq_ignore_ascii_case("equal") || t.eq_ignore_ascii_case("equals") {
            Some(Self::Ascii(b'='))
        } else if t.eq_ignore_ascii_case("comma") {
            Some(Self::Ascii(b','))
        } else if t.eq_ignore_ascii_case("period") || t.eq_ignore_ascii_case("dot") {
            Some(Self::Ascii(b'.'))
        } else if t.eq_ignore_ascii_case("slash") {
            Some(Self::Ascii(b'/'))
        } else if t.eq_ignore_ascii_case("backslash") {
            Some(Self::Ascii(b'\\'))
        } else if t.eq_ignore_ascii_case("semicolon") {
            Some(Self::Ascii(b';'))
        } else if t.eq_ignore_ascii_case("quote") {
            Some(Self::Ascii(b'\''))
        } else if t.eq_ignore_ascii_case("backquote") {
            Some(Self::Ascii(b'`'))
        } else if t.eq_ignore_ascii_case("bracketleft") {
            Some(Self::Ascii(b'['))
        } else if t.eq_ignore_ascii_case("bracketright") {
            Some(Self::Ascii(b']'))
        } else {
            None
        }
    }

    /// Writes the key's platform display text into `out`.
    pub fn write_formatted(
        self,
        platform: AcceleratorPlatform,
        out: &mut impl Write,
    ) -> fmt::Result {
        match self {
            Self::Ascii(ch) => out.write_char(ch as char),
            Self::Function(n) => write!(out, "F{n}"),
            Self::Enter => out.write_str(if platform.is_macos() { "↩" } else { "Enter" }),
            Self::Escape => out.write_str(if platform.is_macos() { "⎋" } else { "Esc" }),
            Self::Tab => out.write_str(if platform.is_macos() { "⇥" } else { "Tab" }),
            Self::Space => out.write_str(if platform.is_macos() { "␣" } else { "Space" }),
            Self::Backspace => out.write_str(if platform.is_macos() { "⌫" } else { "Backspace" }),
            Self::Delete => out.write_str(if platform.is_macos() { "⌦" } else { "Del" }),
            Self::Insert => out.write_str("Ins"),
            Self::Home => out.write_str(if platform.is_macos() { "↖" } else { "Home" }),
            Self::End => out.write_str(if platform.is_macos() { "↘" } else { "End" }),
            Self::PageUp => out.write_str(if platform.is_macos() { "⇞" } else { "PgUp" }),
            Self::PageDown => out.write_str(if platform.is_macos() { "⇟" } else { "PgDn" }),
            Self::Up => out.write_str(if platform.is_macos() { "↑" } else { "Up" }),
            Self::Down => out.write_str(if platform.is_macos() { "↓" } else { "Down" }),
            Self::Left => out.write_str(if platform.is_macos() { "←" } else { "Left" }),
            Self::Right => out.write_str(if platform.is_macos() { "→" } else { "Right" }),
        }
    }

    /// Returns the AppKit `keyEquivalent` string for macOS `NSMenuItem` (lowercase ASCII or
    /// Cocoa function-key UTF-8 scalar).
    pub fn macos_key_equivalent(self) -> Option<&'static str> {
        match self {
            Self::Ascii(b) => ascii_lowercase_str(b),
            Self::Enter => Some("\r"),
            Self::Escape => Some("\u{001B}"),
            Self::Tab => Some("\t"),
            Self::Space => Some(" "),
            Self::Backspace => Some("\u{0008}"),
            Self::Delete => Some("\u{F728}"),
            Self::Insert => Some("\u{F727}"),
            Self::Home => Some("\u{F729}"),
            Self::End => Some("\u{F72B}"),
            Self::PageUp => Some("\u{F72C}"),
            Self::PageDown => Some("\u{F72D}"),
            Self::Up => Some("\u{F700}"),
            Self::Down => Some("\u{F701}"),
            Self::Left => Some("\u{F702}"),
            Self::Right => Some("\u{F703}"),
            Self::Function(n) => macos_fn_key_str(n),
        }
    }
}

/// Parsed portable desktop keyboard shortcut (`"CmdOrCtrl+Shift+P"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Accelerator {
    pub modifiers: Modifiers,
    pub key: AcceleratorKey,
}

impl Accelerator {
    /// Parses a portable accelerator string without heap allocation.
    ///
    /// Supports modifiers `CmdOrCtrl`/`CommandOrControl`, `Cmd`/`Command`/`Meta`/`Super`,
    /// `Ctrl`/`Control`, `Alt`/`Option`, `Shift`, separated by `+`.
    /// Trailing `+` is parsed as the `'+'` key (e.g. `"CmdOrCtrl++"`).
    pub fn parse(spec: &str) -> Option<Self> {
        let trimmed = spec.trim();
        if trimmed.is_empty() {
            return None;
        }

        // Handle trailing `++` meaning literal `+` key (e.g. `"CmdOrCtrl++"` or `"+"`).
        let (prefix, explicit_plus_key) = if trimmed == "+" {
            ("", true)
        } else if let Some(before) = trimmed.strip_suffix("++") {
            (before, true)
        } else {
            (trimmed, false)
        };

        let mut modifiers = Modifiers::NONE;
        let mut key: Option<AcceleratorKey> = if explicit_plus_key {
            Some(AcceleratorKey::Ascii(b'+'))
        } else {
            None
        };

        if !prefix.is_empty() {
            let mut parts = prefix.split('+').peekable();
            while let Some(raw_part) = parts.next() {
                let part = raw_part.trim();
                if part.is_empty() {
                    return None;
                }
                let is_last = parts.peek().is_none() && !explicit_plus_key;
                if is_last {
                    key = Some(AcceleratorKey::parse(part)?);
                } else {
                    let m = parse_modifier(part)?;
                    if modifiers.contains(m) {
                        return None;
                    }
                    modifiers = modifiers.union(m);
                }
            }
        }

        Some(Self {
            modifiers,
            key: key?,
        })
    }

    /// Formats this accelerator into `out` using OS-native conventions (`"⌘⇧P"` on macOS,
    /// `"Ctrl+Shift+P"` on Windows/Linux).
    pub fn format_into(&self, platform: AcceleratorPlatform, out: &mut impl Write) -> fmt::Result {
        let (ctrl, shift, alt, meta) = self.modifiers.resolve(platform);
        if platform.is_macos() {
            // Canonical Apple HIG glyph order: ⌃ ⌥ ⇧ ⌘
            if ctrl {
                out.write_char('⌃')?;
            }
            if alt {
                out.write_char('⌥')?;
            }
            if shift {
                out.write_char('⇧')?;
            }
            if meta {
                out.write_char('⌘')?;
            }
            self.key.write_formatted(platform, out)
        } else {
            let mut first = true;
            for (present, label) in [
                (ctrl, "Ctrl"),
                (alt, "Alt"),
                (shift, "Shift"),
                (meta, if matches!(platform, AcceleratorPlatform::Windows) { "Win" } else { "Super" }),
            ] {
                if present {
                    if !first {
                        out.write_char('+')?;
                    }
                    out.write_str(label)?;
                    first = false;
                }
            }
            if !first {
                out.write_char('+')?;
            }
            self.key.write_formatted(platform, out)
        }
    }

    /// Formats this accelerator into a newly allocated display `String` for `platform`.
    pub fn format_for_platform(&self, platform: AcceleratorPlatform) -> String {
        let mut out = String::with_capacity(20);
        let _ = self.format_into(platform, &mut out);
        out
    }

    /// Zero-allocation match against a live key event (`key`, modifier flags, target `platform`).
    #[inline]
    pub fn matches(
        &self,
        key: &str,
        ctrl: bool,
        shift: bool,
        alt: bool,
        meta: bool,
        platform: AcceleratorPlatform,
    ) -> bool {
        let (exp_ctrl, exp_shift, exp_alt, exp_meta) = self.modifiers.resolve(platform);
        if ctrl != exp_ctrl || shift != exp_shift || alt != exp_alt || meta != exp_meta {
            return false;
        }
        let parsed = if key == " " {
            Some(AcceleratorKey::Space)
        } else {
            AcceleratorKey::parse(key)
        };
        parsed == Some(self.key)
    }

    /// Parses `spec` and matches a live key event with **zero heap allocations**.
    #[inline]
    pub fn matches_str(
        spec: &str,
        key: &str,
        ctrl: bool,
        shift: bool,
        alt: bool,
        meta: bool,
        platform: AcceleratorPlatform,
    ) -> bool {
        Self::parse(spec).is_some_and(|acc| acc.matches(key, ctrl, shift, alt, meta, platform))
    }
}

fn parse_modifier(token: &str) -> Option<Modifiers> {
    if token.eq_ignore_ascii_case("cmdorctrl") || token.eq_ignore_ascii_case("commandorcontrol") {
        Some(Modifiers::CMD_OR_CTRL)
    } else if token.eq_ignore_ascii_case("ctrl") || token.eq_ignore_ascii_case("control") {
        Some(Modifiers::CTRL)
    } else if token.eq_ignore_ascii_case("shift") {
        Some(Modifiers::SHIFT)
    } else if token.eq_ignore_ascii_case("alt") || token.eq_ignore_ascii_case("option") {
        Some(Modifiers::ALT)
    } else if token.eq_ignore_ascii_case("cmd")
        || token.eq_ignore_ascii_case("command")
        || token.eq_ignore_ascii_case("meta")
        || token.eq_ignore_ascii_case("super")
    {
        Some(Modifiers::META)
    } else {
        None
    }
}

fn parse_small_u8(bytes: &[u8]) -> Option<u8> {
    if bytes.is_empty() || bytes.len() > 2 {
        return None;
    }
    let mut val = 0u8;
    for &b in bytes {
        if !b.is_ascii_digit() {
            return None;
        }
        val = val.checked_mul(10)?.checked_add(b - b'0')?;
    }
    Some(val)
}

fn ascii_lowercase_str(b: u8) -> Option<&'static str> {
    const TABLE: &str = "abcdefghijklmnopqrstuvwxyz0123456789,./;'[]\\-=+`";
    let lower = b.to_ascii_lowercase();
    let idx = TABLE.as_bytes().iter().position(|&c| c == lower)?;
    Some(&TABLE[idx..idx + 1])
}

fn macos_fn_key_str(n: u8) -> Option<&'static str> {
    const FKEYS: [&str; 24] = [
        "\u{F704}", "\u{F705}", "\u{F706}", "\u{F707}", "\u{F708}", "\u{F709}", "\u{F70A}",
        "\u{F70B}", "\u{F70C}", "\u{F70D}", "\u{F70E}", "\u{F70F}", "\u{F710}", "\u{F711}",
        "\u{F712}", "\u{F713}", "\u{F714}", "\u{F715}", "\u{F716}", "\u{F717}", "\u{F718}",
        "\u{F719}", "\u{F71A}", "\u{F71B}",
    ];
    let idx = usize::from(n.checked_sub(1)?);
    FKEYS.get(idx).copied()
}
