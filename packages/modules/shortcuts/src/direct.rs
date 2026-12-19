//! Stateful Direct-First [`ShortcutsHybrid`](crate::spec::ShortcutsHybrid) engine delegating
//! directly to [`crate::ShortcutRegistry`] and `nativeview-shortcuts`'s zero-allocation key
//! matching, validation, conflict detection, and hint formatting.

use nativeview_abi::NvModStatus;

use crate::spec::{
    KeyTrigger as WireKeyTrigger, NamedShortcutKey as WireNamedShortcutKey,
    PhysicalKeyCode as WirePhysicalKeyCode, PlatformKeyStyle as WirePlatformKeyStyle,
    ShortcutConflict as WireShortcutConflict, ShortcutInput as WireShortcutInput,
    ShortcutInputPolicy as WireShortcutInputPolicy, ShortcutSpec as WireShortcutSpec,
    ShortcutsHybrid,
};
use crate::{
    detect_shortcut_conflicts, KeyTrigger, ModFlags, NamedShortcutKey, PhysicalKeyCode,
    PlatformKeyStyle, ShortcutId, ShortcutInput, ShortcutInputPolicy, ShortcutRegistry,
    ShortcutScopeId, ShortcutSpec,
};

#[inline]
const fn from_wire_platform(style: WirePlatformKeyStyle) -> PlatformKeyStyle {
    match style {
        WirePlatformKeyStyle::Apple => PlatformKeyStyle::Apple,
        WirePlatformKeyStyle::Standard => PlatformKeyStyle::Standard,
    }
}

#[inline]
const fn to_wire_platform(style: PlatformKeyStyle) -> WirePlatformKeyStyle {
    match style {
        PlatformKeyStyle::Apple => WirePlatformKeyStyle::Apple,
        PlatformKeyStyle::Standard => WirePlatformKeyStyle::Standard,
    }
}

#[inline]
const fn from_wire_input_policy(policy: WireShortcutInputPolicy) -> ShortcutInputPolicy {
    match policy {
        WireShortcutInputPolicy::BlockInTextInput => ShortcutInputPolicy::BlockInTextInput,
        WireShortcutInputPolicy::AllowInTextInput => ShortcutInputPolicy::AllowInTextInput,
    }
}

#[inline]
const fn from_wire_physical(code: WirePhysicalKeyCode) -> Option<PhysicalKeyCode> {
    PhysicalKeyCode::try_from_u8(code as u8)
}

#[inline]
const fn to_wire_physical(code: PhysicalKeyCode) -> Option<WirePhysicalKeyCode> {
    WirePhysicalKeyCode::try_from_u32(code.as_u8() as u32)
}

#[inline]
const fn from_wire_named(key: WireNamedShortcutKey) -> Option<NamedShortcutKey> {
    NamedShortcutKey::try_from_u8(key as u8)
}

#[inline]
const fn to_wire_named(key: NamedShortcutKey) -> Option<WireNamedShortcutKey> {
    WireNamedShortcutKey::try_from_u32(key.as_u8() as u32)
}

fn from_wire_spec(spec: &WireShortcutSpec) -> Result<ShortcutSpec, NvModStatus> {
    if !ModFlags::is_valid_bits(spec.mods) {
        return Err(NvModStatus::InvalidArg);
    }
    let mods = ModFlags::from_bits_truncate(spec.mods);
    let trigger = match spec.trigger {
        WireKeyTrigger::Physical(code) => {
            KeyTrigger::Physical(from_wire_physical(code).ok_or(NvModStatus::InvalidArg)?)
        }
        WireKeyTrigger::LogicalChar(cp) => {
            let ch = char::from_u32(cp).ok_or(NvModStatus::InvalidArg)?;
            KeyTrigger::LogicalChar(ch)
        }
        WireKeyTrigger::Named(key) => {
            KeyTrigger::Named(from_wire_named(key).ok_or(NvModStatus::InvalidArg)?)
        }
    };
    Ok(ShortcutSpec {
        mods,
        trigger,
        input_policy: from_wire_input_policy(spec.input_policy),
        prevent_default: spec.prevent_default,
        allow_repeat: spec.allow_repeat,
    })
}

/// Stateful Direct-FFI engine backing [`ShortcutsHybrid`] with one [`ShortcutRegistry`].
#[derive(Debug, Default, Clone)]
pub struct DirectShortcutsEngine {
    registry: ShortcutRegistry,
}

impl DirectShortcutsEngine {
    /// Creates an empty [`DirectShortcutsEngine`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Borrows the underlying [`ShortcutRegistry`].
    #[must_use]
    pub fn registry(&self) -> &ShortcutRegistry {
        &self.registry
    }

    /// Mutably borrows the underlying [`ShortcutRegistry`].
    pub fn registry_mut(&mut self) -> &mut ShortcutRegistry {
        &mut self.registry
    }
}

impl ShortcutsHybrid for DirectShortcutsEngine {
    #[inline]
    fn push_scope(&mut self, priority: i32, active: bool, blocks_lower_scopes: bool) -> u32 {
        let prio = priority.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        self.registry
            .push_scope(prio, active, blocks_lower_scopes)
            .0
    }

    #[inline]
    fn update_scope(
        &mut self,
        scope_id: u32,
        priority: i32,
        active: bool,
        blocks_lower_scopes: bool,
    ) -> bool {
        let prio = priority.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        self.registry
            .update_scope(ShortcutScopeId(scope_id), prio, active, blocks_lower_scopes)
    }

    #[inline]
    fn set_scope_active(&mut self, scope_id: u32, active: bool) -> bool {
        self.registry
            .set_scope_active(ShortcutScopeId(scope_id), active)
    }

    #[inline]
    fn pop_scope(&mut self, scope_id: u32) -> bool {
        self.registry.pop_scope(ShortcutScopeId(scope_id))
    }

    #[inline]
    fn register(&mut self, scope_id: u32, spec: WireShortcutSpec) -> Result<u32, NvModStatus> {
        let sid = ShortcutScopeId(scope_id);
        if !self.registry.has_scope(sid) {
            return Err(NvModStatus::InvalidArg);
        }
        let native = from_wire_spec(&spec)?;
        Ok(self.registry.register(sid, native).0)
    }

    #[inline]
    fn update_binding(
        &mut self,
        binding_id: u32,
        spec: WireShortcutSpec,
    ) -> Result<bool, NvModStatus> {
        let native = from_wire_spec(&spec)?;
        Ok(self.registry.update_binding(ShortcutId(binding_id), native))
    }

    #[inline]
    fn unregister(&mut self, binding_id: u32) -> bool {
        self.registry.unregister(ShortcutId(binding_id))
    }

    #[inline]
    fn clear(&mut self) {
        self.registry.clear();
    }

    #[inline]
    fn resolve(
        &mut self,
        input: WireShortcutInput,
        platform: WirePlatformKeyStyle,
    ) -> Option<u32> {
        let borrowed = ShortcutInput {
            key: input.key.as_str(),
            code: input.code.as_str(),
            ctrl: input.ctrl,
            meta: input.meta,
            shift: input.shift,
            alt: input.alt,
            repeat: input.repeat,
            in_text_input: input.in_text_input,
            is_composing: input.is_composing,
            key_code: input.key_code,
        };
        self.registry
            .resolve(&borrowed, from_wire_platform(platform))
            .map(|id| id.0)
    }

    fn format_hint(
        &mut self,
        spec: WireShortcutSpec,
        platform: WirePlatformKeyStyle,
    ) -> Result<String, NvModStatus> {
        let native = from_wire_spec(&spec)?;
        let mut out = String::new();
        native.format_into(from_wire_platform(platform), &mut out);
        Ok(out)
    }

    fn validate_portable(&mut self, spec: WireShortcutSpec) -> Result<(), String> {
        let native = from_wire_spec(&spec)
            .map_err(|_| "invalid modifier flags or Unicode scalar code point".to_owned())?;
        native.validate_portable().map_err(str::to_owned)
    }

    fn detect_conflicts(&mut self) -> Vec<WireShortcutConflict> {
        detect_shortcut_conflicts(&self.registry)
            .into_iter()
            .map(|c| WireShortcutConflict {
                apple_label: c.apple_label,
                standard_label: c.standard_label,
                winner_binding_id: c.winner_binding_id,
                winner_scope_id: c.winner_scope_id,
                winner_priority: i32::from(c.winner_priority),
                shadowed_binding_id: c.shadowed_binding_id,
                shadowed_scope_id: c.shadowed_scope_id,
                shadowed_priority: i32::from(c.shadowed_priority),
                same_scope: c.same_scope,
            })
            .collect()
    }

    #[inline]
    fn detect_platform_from_browser(
        &mut self,
        platform: &str,
        user_agent: &str,
    ) -> WirePlatformKeyStyle {
        to_wire_platform(PlatformKeyStyle::from_browser_strings(platform, user_agent))
    }

    #[inline]
    fn parse_physical_code(&mut self, code: &str) -> Option<WirePhysicalKeyCode> {
        PhysicalKeyCode::from_code_str(code).and_then(to_wire_physical)
    }

    #[inline]
    fn parse_named_key(&mut self, key: &str) -> Option<WireNamedShortcutKey> {
        NamedShortcutKey::from_key_str(key).and_then(to_wire_named)
    }
}
