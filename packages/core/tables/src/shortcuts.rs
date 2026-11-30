//! Store-backed, zero-allocation declarative keyboard shortcut registry and packed rules.
//!
//! [`PackedShortcutRule`] (`2 × u32`) is the canonical wire & hot-path representation shared by:
//! - [`ShortcutRegistry::resolve`] (UI dispatch in `nve-ui`), and
//! - `WebEventState::matches_prevent_default_shortcut` (synchronous Web `preventDefault()`).

use crate::shortcuts_keys::{KeyMatchKind, ModFlags, NamedShortcutKey, PhysicalKeyCode, PlatformKeyStyle};
use crate::tables::resources::MAX_SHORTCUT_BINDINGS;

/// Typed handle identifying a mounted shortcut scope (`#[repr(transparent)]`).
#[repr(transparent)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ShortcutScopeId(pub u32);

/// Typed handle identifying a registered shortcut binding (`#[repr(transparent)]`).
#[repr(transparent)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ShortcutId(pub u32);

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

/// Whether a shortcut may fire while focus is inside an editable text control.
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, nve_abi::ReprEnum)]
pub enum ShortcutInputPolicy {
    /// Suppress shortcut while focus is inside a text input / textarea / contenteditable (default).
    #[default]
    BlockInTextInput = 0,
    /// Allow shortcut even when focus is inside a text input (e.g. `PRIMARY+KeyK`, `Escape`).
    AllowInTextInput = 1,
}

/// Declarative keyboard shortcut specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ShortcutSpec {
    pub mods: ModFlags,
    pub trigger: KeyTrigger,
    pub input_policy: ShortcutInputPolicy,
    pub prevent_default: bool,
    pub allow_repeat: bool,
}

impl ShortcutSpec {
    /// Creates a physical-key shortcut (defaults: `BlockInTextInput`, `prevent_default: true`, `allow_repeat: false`).
    #[inline]
    pub const fn physical(mods: ModFlags, code: PhysicalKeyCode) -> Self {
        Self {
            mods,
            trigger: KeyTrigger::Physical(code),
            input_policy: ShortcutInputPolicy::BlockInTextInput,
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
            prevent_default: true,
            allow_repeat: false,
        }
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
    pub key: &'a str,
    pub code: &'a str,
    pub key_code: u32,
    pub meta: bool,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub repeat: bool,
    pub is_composing: bool,
    pub in_text_input: bool,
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
/// - `13..16`: reserved (`0`)
/// - `16..32`: `key_id: u16` (`PhysicalKeyCode` / `NamedShortcutKey`, or `0` for `LogicalChar`)
///
/// `ch: u32`: Unicode scalar value (`char as u32`) for `LogicalChar`, or `0` otherwise.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PackedShortcutRule {
    pub meta: u32,
    pub ch: u32,
}

impl PackedShortcutRule {
    pub const MODS_MASK: u32 = ModFlags::VALID_MASK as u32;
    pub const RESERVED_MASK: u32 = 0x0000_E0E0;
    pub const KIND_SHIFT: u32 = 8;
    pub const KIND_MASK: u32 = 0x3;
    pub const BIT_ALLOW_IN_INPUT: u32 = 1 << 10;
    pub const BIT_PREVENT_DEFAULT: u32 = 1 << 11;
    pub const BIT_ALLOW_REPEAT: u32 = 1 << 12;
    pub const KEY_ID_SHIFT: u32 = 16;

    #[inline(always)]
    pub const fn mods(self) -> ModFlags {
        ModFlags::from_bits_truncate((self.meta & Self::MODS_MASK) as u8)
    }

    #[inline(always)]
    pub const fn kind(self) -> Option<KeyMatchKind> {
        KeyMatchKind::try_from_u8(((self.meta >> Self::KIND_SHIFT) & Self::KIND_MASK) as u8)
    }

    #[inline(always)]
    pub const fn allow_in_input(self) -> bool {
        (self.meta & Self::BIT_ALLOW_IN_INPUT) != 0
    }

    #[inline(always)]
    pub const fn prevent_default(self) -> bool {
        (self.meta & Self::BIT_PREVENT_DEFAULT) != 0
    }

    #[inline(always)]
    pub const fn allow_repeat(self) -> bool {
        (self.meta & Self::BIT_ALLOW_REPEAT) != 0
    }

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
                    // Non-alpha characters (`?`, `[`, `]`, AZERTY digits `0..9`) may require Shift
                    // on some keyboard layouts; honor explicit SHIFT requirement when specified.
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ScopeEntry {
    id: ShortcutScopeId,
    priority: i16,
    order: u32,
    active: bool,
    blocks_lower_scopes: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BindingEntry {
    id: ShortcutId,
    scope: ShortcutScopeId,
    rule: PackedShortcutRule,
}

/// Deterministic, priority-scoped keyboard shortcut registry with zero-allocation resolution.
#[derive(Debug, Default, Clone)]
pub struct ShortcutRegistry {
    next_scope: ShortcutScopeId,
    next_binding: ShortcutId,
    next_order: u32,
    /// Kept sorted in dispatch order: `(priority DESC, order DESC)`.
    scopes: Vec<ScopeEntry>,
    bindings: Vec<BindingEntry>,
}

impl ShortcutRegistry {
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Pushes a new scope and returns its typed [`ShortcutScopeId`].
    pub fn push_scope(
        &mut self,
        priority: i16,
        active: bool,
        blocks_lower_scopes: bool,
    ) -> ShortcutScopeId {
        let id = ShortcutScopeId(self.next_scope.0.wrapping_add(1).max(1));
        self.next_scope = id;
        self.next_order = self.next_order.wrapping_add(1);
        let entry = ScopeEntry {
            id,
            priority,
            order: self.next_order,
            active,
            blocks_lower_scopes,
        };
        let pos = self
            .scopes
            .partition_point(|s| (s.priority, s.order) > (entry.priority, entry.order));
        self.scopes.insert(pos, entry);
        id
    }

    /// Updates a scope's `(priority, active, blocks_lower_scopes)`. Returns `true` if changed.
    pub fn update_scope(
        &mut self,
        id: ShortcutScopeId,
        priority: i16,
        active: bool,
        blocks_lower_scopes: bool,
    ) -> bool {
        let Some(idx) = self.scopes.iter().position(|s| s.id == id) else {
            return false;
        };
        let cur = self.scopes[idx];
        if cur.priority == priority
            && cur.active == active
            && cur.blocks_lower_scopes == blocks_lower_scopes
        {
            return false;
        }
        let mut updated = cur;
        updated.priority = priority;
        updated.active = active;
        updated.blocks_lower_scopes = blocks_lower_scopes;
        if cur.priority == priority {
            self.scopes[idx] = updated;
        } else {
            self.scopes.remove(idx);
            let pos = self
                .scopes
                .partition_point(|s| (s.priority, s.order) > (updated.priority, updated.order));
            self.scopes.insert(pos, updated);
        }
        true
    }

    /// Sets only a scope's `active` flag (a modal closing between renders). Returns `true` if
    /// changed. Dispatch order is unaffected, so no re-sort.
    pub fn set_scope_active(&mut self, id: ShortcutScopeId, active: bool) -> bool {
        let Some(scope) = self.scopes.iter_mut().find(|s| s.id == id) else {
            return false;
        };
        let changed = scope.active != active;
        scope.active = active;
        changed
    }

    /// Removes a scope and all bindings registered inside it.
    pub fn pop_scope(&mut self, id: ShortcutScopeId) -> bool {
        let Some(idx) = self.scopes.iter().position(|s| s.id == id) else {
            return false;
        };
        self.scopes.remove(idx);
        self.bindings.retain(|b| b.scope != id);
        true
    }

    /// Registers a shortcut binding inside `scope` and returns its typed [`ShortcutId`].
    pub fn register(&mut self, scope: ShortcutScopeId, spec: ShortcutSpec) -> ShortcutId {
        let id = ShortcutId(self.next_binding.0.wrapping_add(1).max(1));
        self.next_binding = id;
        self.bindings.push(BindingEntry {
            id,
            scope,
            rule: spec.pack(),
        });
        id
    }

    /// Updates an existing binding's [`ShortcutSpec`]. Returns `true` if the packed rule changed.
    pub fn update_binding(&mut self, id: ShortcutId, spec: ShortcutSpec) -> bool {
        let rule = spec.pack();
        let Some(entry) = self.bindings.iter_mut().find(|b| b.id == id) else {
            return false;
        };
        if entry.rule == rule {
            return false;
        }
        entry.rule = rule;
        true
    }

    /// Unregisters a shortcut binding. Returns `true` if present.
    pub fn unregister(&mut self, id: ShortcutId) -> bool {
        let Some(idx) = self.bindings.iter().position(|b| b.id == id) else {
            return false;
        };
        self.bindings.remove(idx);
        true
    }

    /// Resolves the highest-priority active shortcut matching `input` with **zero allocations**.
    ///
    /// Inactive scopes (`active == false`, e.g. closed `keep_mounted` dialogs) are skipped
    /// completely — neither their bindings nor their `blocks_lower_scopes` barrier take effect.
    #[inline]
    pub fn resolve(
        &self,
        input: &ShortcutInput<'_>,
        platform: PlatformKeyStyle,
    ) -> Option<ShortcutId> {
        if input.is_ime_composition() {
            return None;
        }
        for scope in &self.scopes {
            if !scope.active {
                continue;
            }
            // Most recently registered binding in the same scope wins on conflict.
            for binding in self.bindings.iter().rev() {
                if binding.scope == scope.id && binding.rule.matches_non_ime(input, platform) {
                    return Some(binding.id);
                }
            }
            if scope.blocks_lower_scopes {
                return None;
            }
        }
        None
    }

    /// Collects all currently reachable active [`PackedShortcutRule`]s (stopping at the first
    /// active blocking scope, capped at [`MAX_SHORTCUT_BINDINGS`]) into `out` without allocating
    /// when `out` already has capacity.
    pub fn collect_active_packed(&self, out: &mut Vec<PackedShortcutRule>) {
        out.clear();
        for scope in &self.scopes {
            if !scope.active {
                continue;
            }
            for binding in self.bindings.iter().rev() {
                if binding.scope == scope.id && binding.rule.is_valid() {
                    if out.len() >= MAX_SHORTCUT_BINDINGS {
                        return;
                    }
                    out.push(binding.rule);
                }
            }
            if scope.blocks_lower_scopes {
                break;
            }
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.bindings.is_empty()
    }
}
