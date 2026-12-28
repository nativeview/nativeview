//! Declarative shortcut specs, borrowed key inputs, and 2-word packed hot-path rules.

use crate::keys::{KeyMatchKind, ModFlags, NamedShortcutKey, PhysicalKeyCode, PlatformKeyStyle};

/// Trigger specification distinguishing physical key positions, layout characters, and named keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyTrigger {
    /// Physical W3C `code` position (e.g. `KeyK` fires even on Cyrillic/Greek keyboard layouts).
    Physical(PhysicalKeyCode),
    /// Layout-aware character (e.g. `?`, `[`, `]`, `Cmd+Z` on AZERTY/QWERTZ).
    LogicalChar(char),
    /// Named W3C `key` (e.g. `Escape`, `Enter`, `ArrowDown`, `F5`).
    Named(NamedShortcutKey),
}

pub use crate::spec::{ShortcutControlPolicy, ShortcutInputPolicy};

/// Declarative keyboard shortcut specification.
///
/// # Examples
///
/// ```rust
/// use nativeview_shortcuts::{ModFlags, PhysicalKeyCode, PlatformKeyStyle, ShortcutSpec};
///
/// let spec = ShortcutSpec::physical(ModFlags::PRIMARY | ModFlags::SHIFT, PhysicalKeyCode::KeyP)
///     .allow_in_text_input();
/// assert!(spec.validate_portable().is_ok());
///
/// let mut label = String::new();
/// spec.format_into(PlatformKeyStyle::Standard, &mut label);
/// assert_eq!(label, "Ctrl+Shift+P");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ShortcutSpec {
    /// Required modifier flags (`PRIMARY`, `CTRL`, `META`, `SHIFT`, `ALT`).
    pub mods: ModFlags,
    /// Key trigger (physical position, logical character, or named W3C key).
    pub trigger: KeyTrigger,
    /// Whether this shortcut may fire while focus is inside a text input.
    pub input_policy: ShortcutInputPolicy,
    /// Whether an activation-key shortcut (`Enter` / `Space`) may steal focus from interactive controls.
    pub control_policy: ShortcutControlPolicy,
    /// Whether web/native hosts should call `preventDefault()` when matched.
    pub prevent_default: bool,
    /// Whether held key-repeat events re-fire this shortcut.
    pub allow_repeat: bool,
}

impl ShortcutSpec {
    /// Creates a physical-key shortcut (defaults: `BlockInTextInput`, `BlockOnInteractiveControl`,
    /// `prevent_default: true`, `allow_repeat: false`).
    #[inline]
    pub const fn physical(mods: ModFlags, code: PhysicalKeyCode) -> Self {
        Self {
            mods,
            trigger: KeyTrigger::Physical(code),
            input_policy: ShortcutInputPolicy::BlockInTextInput,
            control_policy: ShortcutControlPolicy::BlockOnInteractiveControl,
            prevent_default: true,
            allow_repeat: false,
        }
    }

    /// Creates a layout-aware character shortcut. ASCII letters are canonicalized to lowercase.
    #[inline]
    pub const fn logical_char(mods: ModFlags, ch: char) -> Self {
        let canonical = if ch.is_ascii_uppercase() {
            ch.to_ascii_lowercase()
        } else {
            ch
        };
        Self {
            mods,
            trigger: KeyTrigger::LogicalChar(canonical),
            input_policy: ShortcutInputPolicy::BlockInTextInput,
            control_policy: ShortcutControlPolicy::BlockOnInteractiveControl,
            prevent_default: true,
            allow_repeat: false,
        }
    }

    /// Creates a named-key shortcut (`Escape`, `Enter`, `Arrow*`, `F1..F12`, etc.).
    #[inline]
    pub const fn named(mods: ModFlags, key: NamedShortcutKey) -> Self {
        Self {
            mods,
            trigger: KeyTrigger::Named(key),
            input_policy: ShortcutInputPolicy::BlockInTextInput,
            control_policy: ShortcutControlPolicy::BlockOnInteractiveControl,
            prevent_default: true,
            allow_repeat: false,
        }
    }

    /// Permits an activation-key shortcut (`Enter`/`Space`) to fire even when a focused button or
    /// interactive control would otherwise handle it.
    #[inline]
    pub const fn allow_on_interactive_control(mut self) -> Self {
        self.control_policy = ShortcutControlPolicy::AllowOnInteractiveControl;
        self
    }

    /// Lets focused interactive controls keep their own `Enter`/`Space` activation (default).
    #[inline]
    pub const fn block_on_interactive_control(mut self) -> Self {
        self.control_policy = ShortcutControlPolicy::BlockOnInteractiveControl;
        self
    }

    /// Chains `next` after `self` to form a multi-key chord sequence (e.g. `g` then `p`).
    #[inline]
    pub const fn then(self, next: ShortcutSpec) -> super::ShortcutSequence {
        super::ShortcutSequence::single(self).then(next)
    }

    /// Permits the shortcut to fire even when a text input holds focus.
    #[inline]
    pub const fn allow_in_text_input(mut self) -> Self {
        self.input_policy = ShortcutInputPolicy::AllowInTextInput;
        self
    }

    /// Suppresses the shortcut when a text input holds focus.
    #[inline]
    pub const fn block_in_text_input(mut self) -> Self {
        self.input_policy = ShortcutInputPolicy::BlockInTextInput;
        self
    }

    /// Controls whether the Web host calls synchronous `preventDefault()` when this rule matches.
    #[inline]
    pub const fn prevent_default(mut self, enabled: bool) -> Self {
        self.prevent_default = enabled;
        self
    }

    /// Controls whether held key-repeat events re-fire this shortcut.
    #[inline]
    pub const fn allow_repeat(mut self, enabled: bool) -> Self {
        self.allow_repeat = enabled;
        self
    }

    /// Validates cross-platform portability constraints:
    /// - rejects [`PhysicalKeyCode::None`],
    /// - rejects null/control `LogicalChar`,
    /// - rejects `ModFlags::ALT` + ASCII alphabetic `LogicalChar` (macOS Option+letter produces
    ///   composed characters like `ø`/`∑`; callers must use [`KeyTrigger::Physical`] instead).
    #[inline]
    pub const fn validate_portable(&self) -> Result<(), &'static str> {
        match self.trigger {
            KeyTrigger::Physical(PhysicalKeyCode::None) => {
                Err("ShortcutSpec::Physical cannot use PhysicalKeyCode::None")
            }
            KeyTrigger::LogicalChar(ch) if ch == '\0' || ch.is_control() => {
                Err("ShortcutSpec::LogicalChar cannot use null or control characters")
            }
            KeyTrigger::LogicalChar(ch)
                if self.mods.contains(ModFlags::ALT) && ch.is_ascii_alphabetic() =>
            {
                Err("ALT + ASCII letter must use KeyTrigger::Physical for macOS Option-key portability")
            }
            _ => Ok(()),
        }
    }

    /// Packs this spec into a 2-word [`PackedShortcutRule`] for store publication and matching.
    #[inline]
    pub const fn pack(&self) -> PackedShortcutRule {
        let (kind, key_id, ch) = match self.trigger {
            KeyTrigger::LogicalChar(c) => {
                let canonical = if c.is_ascii_uppercase() {
                    c.to_ascii_lowercase()
                } else {
                    c
                };
                (KeyMatchKind::LogicalChar, 0u16, canonical as u32)
            }
            KeyTrigger::Named(k) => (KeyMatchKind::NamedKey, k.as_u8() as u16, 0u32),
            KeyTrigger::Physical(code) => (KeyMatchKind::PhysicalCode, code.as_u8() as u16, 0u32),
        };
        let mut meta = (self.mods.bits() & ModFlags::VALID_MASK) as u32;
        meta |= (kind.as_u8() as u32) << PackedShortcutRule::KIND_SHIFT;
        if matches!(self.input_policy, ShortcutInputPolicy::AllowInTextInput) {
            meta |= PackedShortcutRule::BIT_ALLOW_IN_INPUT;
        }
        if self.prevent_default {
            meta |= PackedShortcutRule::BIT_PREVENT_DEFAULT;
        }
        if self.allow_repeat {
            meta |= PackedShortcutRule::BIT_ALLOW_REPEAT;
        }
        if matches!(
            self.control_policy,
            ShortcutControlPolicy::AllowOnInteractiveControl
        ) {
            meta |= PackedShortcutRule::BIT_ALLOW_ON_INTERACTIVE_CONTROL;
        }
        meta |= (key_id as u32) << PackedShortcutRule::KEY_ID_SHIFT;
        PackedShortcutRule { meta, ch }
    }

    /// Appends a platform-idiomatic shortcut hint (e.g. `"⌘K"` on Apple, `"Ctrl+K"` on Standard)
    /// into `out` without intermediate allocations.
    pub fn format_into(&self, platform: PlatformKeyStyle, out: &mut String) {
        let mods = self.mods.resolve_for_platform(platform);
        match platform {
            PlatformKeyStyle::Apple => {
                if mods.ctrl {
                    out.push('⌃');
                }
                if mods.alt {
                    out.push('⌥');
                }
                if mods.shift {
                    out.push('⇧');
                }
                if mods.meta {
                    out.push('⌘');
                }
            }
            PlatformKeyStyle::Standard => {
                if mods.ctrl {
                    out.push_str("Ctrl+");
                }
                if mods.alt {
                    out.push_str("Alt+");
                }
                if mods.shift {
                    out.push_str("Shift+");
                }
                if mods.meta {
                    out.push_str("Meta+");
                }
            }
        }
        match self.trigger {
            KeyTrigger::Physical(code) => out.push_str(code.display_label()),
            KeyTrigger::Named(key) => out.push_str(key.display_label(platform)),
            KeyTrigger::LogicalChar(' ') => out.push_str("Space"),
            KeyTrigger::LogicalChar(c) => {
                if c.is_ascii_lowercase() {
                    out.push(c.to_ascii_uppercase());
                } else {
                    out.push(c);
                }
            }
        }
    }
}

/// Borrowed keyboard input snapshot evaluated against shortcut rules (zero allocations).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ShortcutInput<'a> {
    /// W3C `KeyboardEvent.key` string (character or named key).
    pub key: &'a str,
    /// W3C `KeyboardEvent.code` physical key string.
    pub code: &'a str,
    /// Legacy numeric `keyCode` (used to detect `229` IME composition).
    pub key_code: u32,
    /// Whether `Meta` (`Command` / `Super`) is pressed.
    pub meta: bool,
    /// Whether `Control` is pressed.
    pub ctrl: bool,
    /// Whether `Shift` is pressed.
    pub shift: bool,
    /// Whether `Alt` / `Option` is pressed.
    pub alt: bool,
    /// Whether this event is an OS auto-repeat while the key is held.
    pub repeat: bool,
    /// Whether an IME composition session is active.
    pub is_composing: bool,
    /// Whether keyboard focus currently resides inside an editable text control.
    pub in_text_input: bool,
    /// Whether keyboard focus currently resides on an interactive activation control (`Button`,
    /// `Pressable`, `Link`, `Switch`, `Checkbox`, etc.) that handles its own `Enter`/`Space`.
    pub in_interactive_control: bool,
}

impl<'a> ShortcutInput<'a> {
    /// Returns `true` when this key event represents active IME composition and must never trigger
    /// a shortcut (`isComposing`, legacy `keyCode === 229`, or `"Process"` / `"Dead"`).
    #[inline]
    pub fn is_ime_composition(&self) -> bool {
        self.is_composing || self.key_code == 229 || matches!(self.key, "Process" | "Dead")
    }
}

/// Compact 2-word (`8 B`) wire & hot-path representation of a single active shortcut rule.
///
/// Bit layout of `meta: u32`:
/// - `0..5`: [`ModFlags`] (`PRIMARY`, `CTRL`, `META`, `SHIFT`, `ALT`)
/// - `5..8`: reserved (`0`)
/// - `8..10`: [`KeyMatchKind`] (`0 = LogicalChar`, `1 = NamedKey`, `2 = PhysicalCode`)
/// - `10`: `allow_in_input`
/// - `11`: `prevent_default`
/// - `12`: `allow_repeat`
/// - `13`: `allow_on_interactive_control`
/// - `14..16`: reserved (`0`)
/// - `16..32`: `key_id: u16` (`PhysicalKeyCode` / `NamedShortcutKey`, or `0` for `LogicalChar`)
///
/// `ch: u32`: Unicode scalar value (`char as u32`) for `LogicalChar`, or `0` otherwise.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct PackedShortcutRule {
    /// Packed modifier flags, match kind, boolean flags, and `key_id`.
    pub meta: u32,
    /// Unicode scalar value for `KeyMatchKind::LogicalChar`, or `0` otherwise.
    pub ch: u32,
}

impl PackedShortcutRule {
    /// Bitmask covering the 5 [`ModFlags`] bits in `meta`.
    pub const MODS_MASK: u32 = ModFlags::VALID_MASK as u32;
    /// Bitmask of reserved zero bits in `meta` (`5..8` and `14..16`).
    pub const RESERVED_MASK: u32 = 0x0000_C0E0;
    /// Bit shift for the 2-bit [`KeyMatchKind`] field in `meta`.
    pub const KIND_SHIFT: u32 = 8;
    /// Unshifted 2-bit mask for [`KeyMatchKind`].
    pub const KIND_MASK: u32 = 0x3;
    /// Flag bit in `meta` permitting the rule inside text inputs.
    pub const BIT_ALLOW_IN_INPUT: u32 = 1 << 10;
    /// Flag bit in `meta` requesting host `preventDefault()`.
    pub const BIT_PREVENT_DEFAULT: u32 = 1 << 11;
    /// Flag bit in `meta` permitting auto-repeat triggers.
    pub const BIT_ALLOW_REPEAT: u32 = 1 << 12;
    /// Flag bit in `meta` permitting activation-key rules (`Enter`/`Space`) on focused controls.
    pub const BIT_ALLOW_ON_INTERACTIVE_CONTROL: u32 = 1 << 13;
    /// Bit shift for the upper 16-bit key identifier in `meta`.
    pub const KEY_ID_SHIFT: u32 = 16;

    /// Decodes the [`ModFlags`] stored in `meta`.
    #[inline(always)]
    pub const fn mods(self) -> ModFlags {
        ModFlags::from_bits_truncate((self.meta & Self::MODS_MASK) as u8)
    }

    /// Decodes the [`KeyMatchKind`] discriminant stored in `meta`.
    #[inline(always)]
    pub const fn kind(self) -> Option<KeyMatchKind> {
        KeyMatchKind::try_from_u8(((self.meta >> Self::KIND_SHIFT) & Self::KIND_MASK) as u8)
    }

    /// Returns whether this rule may fire while focus is inside a text input.
    #[inline(always)]
    pub const fn allow_in_input(self) -> bool {
        (self.meta & Self::BIT_ALLOW_IN_INPUT) != 0
    }

    /// Returns whether matching this rule requests host `preventDefault()`.
    #[inline(always)]
    pub const fn prevent_default(self) -> bool {
        (self.meta & Self::BIT_PREVENT_DEFAULT) != 0
    }

    /// Returns whether held key-repeat events re-fire this rule.
    #[inline(always)]
    pub const fn allow_repeat(self) -> bool {
        (self.meta & Self::BIT_ALLOW_REPEAT) != 0
    }

    /// Returns whether this rule may steal `Enter`/`Space` from focused interactive controls.
    #[inline(always)]
    pub const fn allow_on_interactive_control(self) -> bool {
        (self.meta & Self::BIT_ALLOW_ON_INTERACTIVE_CONTROL) != 0
    }

    /// Returns `true` when this rule binds a control's own activation key (`Enter` / `Shift+Enter`
    /// or unmodified `Space`, with no `PRIMARY`/`CTRL`/`META`/`ALT` modifier; `Shift+Space` is
    /// excluded to match browser/Web button activation semantics).
    #[inline]
    pub const fn is_control_activation_key(self) -> bool {
        let mods = self.mods();
        if mods.contains(ModFlags::PRIMARY)
            || mods.contains(ModFlags::CTRL)
            || mods.contains(ModFlags::META)
            || mods.contains(ModFlags::ALT)
        {
            return false;
        }
        let has_shift = mods.contains(ModFlags::SHIFT);
        match self.kind() {
            Some(KeyMatchKind::NamedKey) => {
                let id = self.key_id() as u8;
                id == NamedShortcutKey::Enter.as_u8()
                    || (!has_shift && id == NamedShortcutKey::Space.as_u8())
            }
            Some(KeyMatchKind::LogicalChar) => !has_shift && self.ch == (' ' as u32),
            Some(KeyMatchKind::PhysicalCode) => {
                let id = self.key_id() as u8;
                id == PhysicalKeyCode::Enter.as_u8()
                    || id == PhysicalKeyCode::NumpadEnter.as_u8()
                    || (!has_shift && id == PhysicalKeyCode::Space.as_u8())
            }
            None => false,
        }
    }

    /// Returns the packed 16-bit key ID (`PhysicalKeyCode` / `NamedShortcutKey`, or `0`).
    #[inline(always)]
    pub const fn key_id(self) -> u16 {
        (self.meta >> Self::KEY_ID_SHIFT) as u16
    }

    /// Validates all reserved bits, discriminants, key IDs, and Unicode scalar invariants.
    #[inline]
    pub const fn is_valid(self) -> bool {
        if (self.meta & Self::RESERVED_MASK) != 0 {
            return false;
        }
        let Some(kind) = self.kind() else {
            return false;
        };
        let key_id = self.key_id();
        match kind {
            KeyMatchKind::LogicalChar => {
                if key_id != 0 || self.ch == 0 {
                    return false;
                }
                match char::from_u32(self.ch) {
                    Some(c) => !c.is_control(),
                    None => false,
                }
            }
            KeyMatchKind::NamedKey => {
                self.ch == 0
                    && key_id <= u8::MAX as u16
                    && NamedShortcutKey::try_from_u8(key_id as u8).is_some()
            }
            KeyMatchKind::PhysicalCode => {
                if self.ch != 0 || key_id == 0 || key_id > u8::MAX as u16 {
                    return false;
                }
                PhysicalKeyCode::try_from_u8(key_id as u8).is_some()
            }
        }
    }

    /// Unpacks a validated [`PackedShortcutRule`] back into its declarative [`ShortcutSpec`].
    #[inline]
    pub const fn unpack(self) -> Option<ShortcutSpec> {
        if !self.is_valid() {
            return None;
        }
        let Some(kind) = self.kind() else {
            return None;
        };
        let trigger = match kind {
            KeyMatchKind::LogicalChar => match char::from_u32(self.ch) {
                Some(c) => KeyTrigger::LogicalChar(c),
                None => return None,
            },
            KeyMatchKind::NamedKey => match NamedShortcutKey::try_from_u8(self.key_id() as u8) {
                Some(k) => KeyTrigger::Named(k),
                None => return None,
            },
            KeyMatchKind::PhysicalCode => match PhysicalKeyCode::try_from_u8(self.key_id() as u8) {
                Some(code) => KeyTrigger::Physical(code),
                None => return None,
            },
        };
        let input_policy = if self.allow_in_input() {
            ShortcutInputPolicy::AllowInTextInput
        } else {
            ShortcutInputPolicy::BlockInTextInput
        };
        let control_policy = if self.allow_on_interactive_control() {
            ShortcutControlPolicy::AllowOnInteractiveControl
        } else {
            ShortcutControlPolicy::BlockOnInteractiveControl
        };
        Some(ShortcutSpec {
            mods: self.mods(),
            trigger,
            input_policy,
            control_policy,
            prevent_default: self.prevent_default(),
            allow_repeat: self.allow_repeat(),
        })
    }

    /// Evaluates this packed rule against `input` for `platform` with zero heap allocations.
    #[inline]
    pub fn matches(self, input: &ShortcutInput<'_>, platform: PlatformKeyStyle) -> bool {
        if input.is_ime_composition() {
            return false;
        }
        self.matches_non_ime(input, platform)
    }

    /// Hot-loop matcher assuming the caller already rejected `input.is_ime_composition()` once.
    #[inline]
    pub fn matches_non_ime(self, input: &ShortcutInput<'_>, platform: PlatformKeyStyle) -> bool {
        if input.repeat && !self.allow_repeat() {
            return false;
        }
        if input.in_text_input && !self.allow_in_input() {
            return false;
        }
        if input.in_interactive_control
            && !self.allow_on_interactive_control()
            && self.is_control_activation_key()
        {
            return false;
        }
        let Some(kind) = self.kind() else {
            return false;
        };
        let expected = self.mods().resolve_for_platform(platform);
        if input.ctrl != expected.ctrl || input.meta != expected.meta || input.alt != expected.alt {
            return false;
        }
        match kind {
            KeyMatchKind::PhysicalCode => {
                if input.shift != expected.shift {
                    return false;
                }
                let Some(target) = PhysicalKeyCode::try_from_u8(self.key_id() as u8) else {
                    return false;
                };
                if matches!(target, PhysicalKeyCode::None) {
                    return false;
                }
                let actual = if !input.code.is_empty() {
                    PhysicalKeyCode::from_code_str(input.code)
                } else {
                    single_char_key(input.key).and_then(PhysicalKeyCode::from_ascii_fallback)
                };
                actual == Some(target)
            }
            KeyMatchKind::NamedKey => {
                if input.shift != expected.shift {
                    return false;
                }
                let Some(target) = NamedShortcutKey::try_from_u8(self.key_id() as u8) else {
                    return false;
                };
                NamedShortcutKey::from_key_str(input.key) == Some(target)
            }
            KeyMatchKind::LogicalChar => {
                let Some(target) = char::from_u32(self.ch) else {
                    return false;
                };
                if platform == PlatformKeyStyle::Apple
                    && self.mods().contains(ModFlags::ALT)
                    && target.is_ascii_alphabetic()
                {
                    return false;
                }
                let Some(actual) = single_char_key(input.key) else {
                    return false;
                };
                if target.is_ascii_alphabetic() {
                    input.shift == expected.shift && actual.eq_ignore_ascii_case(&target)
                } else {
                    (!expected.shift || input.shift) && actual == target
                }
            }
        }
    }
}

#[inline]
fn single_char_key(key: &str) -> Option<char> {
    if matches!(key, "Space" | "Spacebar") {
        return Some(' ');
    }
    let mut chars = key.chars();
    let first = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    Some(first)
}
