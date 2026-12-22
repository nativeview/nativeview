//! Compact semantic color token identifiers ([`TokenPaletteId`], [`SemanticColorSlot`],
//! [`SemanticColorBindings`]) and theme attribute sanitization.

use nativeview_abi::ColorRgba;

/// Number of built-in semantic color roles (`nativeview_abi::SemanticColor::COUNT`).
pub use nativeview_abi::SEMANTIC_COLOR_COUNT;

/// Maximum byte length of a sanitized `data-nv-theme` identifier.
pub const MAX_THEME_ATTR_ID_LEN: usize = 64;

const SLOT_ROLE_MASK: u16 = 0x007F;
const SLOT_ALPHA_FLAG: u16 = 0x0080;
const SLOT_NONE_RAW: u16 = SLOT_ROLE_MASK;

/// Identifier for a semantic color palette stored in [`super::TokenTable`].
///
/// [`TokenPaletteId::ROOT`] (`0`) refers to the store's root (`:root`) palette; non-zero IDs
/// identify nested scoped palettes (`[data-nv-theme="..."]`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct TokenPaletteId(pub u32);

impl TokenPaletteId {
    /// Root palette identifier (`:root`).
    pub const ROOT: Self = Self(0);

    /// Returns `true` when this ID refers to the root palette.
    #[inline]
    pub const fn is_root(self) -> bool {
        self.0 == 0
    }

    /// Raw numeric identifier (`0` = root, `1..` = nested scopes).
    #[inline]
    pub const fn raw(self) -> u32 {
        self.0
    }
}

/// Compact 2-byte semantic color slot binding (`Copy`, zero heap allocations).
///
/// Bit layout:
/// - bits `0..=6`: built-in semantic role index (`0..45`), or `0x7F` for [`Self::NONE`]
/// - bit `7`: `1` when an explicit alpha multiplier is encoded in bits `8..=15`
/// - bits `8..=15`: alpha multiplier `0..=255` (`(alpha * 255.0).round()`) when bit `7` is set
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SemanticColorSlot(u16);

impl Default for SemanticColorSlot {
    #[inline]
    fn default() -> Self {
        Self::NONE
    }
}

impl SemanticColorSlot {
    /// Unbound slot (falls back to concrete stored `Rgba`).
    pub const NONE: Self = Self(SLOT_NONE_RAW);

    /// Binds this slot to a built-in semantic color role index (`0..SEMANTIC_COLOR_COUNT`) at full
    /// role alpha. Out-of-range indices clamp to [`Self::NONE`].
    #[inline]
    pub const fn role(role_index: u8) -> Self {
        if (role_index as usize) < SEMANTIC_COLOR_COUNT {
            Self(role_index as u16)
        } else {
            Self::NONE
        }
    }

    /// Binds this slot to a built-in semantic color role with an explicit 8-bit alpha multiplier
    /// (`0..=255`; `255` encodes full alpha with `has_alpha == false`). `const`-evaluable for
    /// compile-time [`crate::ConstPatchBuf`] construction.
    #[inline]
    pub const fn role_alpha_u8(role_index: u8, alpha_u8: u8) -> Self {
        if (role_index as usize) >= SEMANTIC_COLOR_COUNT {
            return Self::NONE;
        }
        if alpha_u8 == 255 {
            Self(role_index as u16)
        } else {
            Self((role_index as u16) | SLOT_ALPHA_FLAG | ((alpha_u8 as u16) << 8))
        }
    }

    /// Binds this slot to a built-in semantic color role with a multiplicative alpha factor
    /// (`0.0..=1.0`). Factors `>= 1.0 - 1e-4` encode as full alpha (`has_alpha == false`).
    #[inline]
    pub fn role_alpha(role_index: u8, alpha: f32) -> Self {
        if (role_index as usize) >= SEMANTIC_COLOR_COUNT {
            return Self::NONE;
        }
        let a = if alpha.is_finite() { alpha.clamp(0.0, 1.0) } else { 0.0 };
        if a >= 1.0 - 1e-4 {
            Self(role_index as u16)
        } else {
            let a_u8 = (a * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            Self::role_alpha_u8(role_index, a_u8)
        }
    }

    /// Raw 16-bit packed representation of this slot (for `WordOpKind::SemanticColor`).
    #[inline(always)]
    pub const fn raw(self) -> u16 {
        self.0
    }

    /// Reconstructs a [`SemanticColorSlot`] from its raw 16-bit encoding, returning `None` if the
    /// bits are non-canonical (invalid role index or non-zero alpha byte without `SLOT_ALPHA_FLAG`).
    #[inline(always)]
    pub const fn from_raw(raw: u16) -> Option<Self> {
        if raw == SLOT_NONE_RAW {
            return Some(Self::NONE);
        }
        Self::from_bound_raw(raw)
    }

    /// Reconstructs a bound (`is_some() == true`) [`SemanticColorSlot`] from its raw 16-bit
    /// encoding, rejecting [`Self::NONE`], out-of-range roles, and non-zero upper bytes when no
    /// alpha multiplier flag is set.
    #[inline(always)]
    pub const fn from_bound_raw(raw: u16) -> Option<Self> {
        let idx = (raw & SLOT_ROLE_MASK) as usize;
        if idx >= SEMANTIC_COLOR_COUNT {
            return None;
        }
        if (raw & SLOT_ALPHA_FLAG) == 0 && (raw >> 8) != 0 {
            return None;
        }
        Some(Self(raw))
    }

    /// Returns `true` when this slot is unbound.
    #[inline]
    pub const fn is_none(self) -> bool {
        (self.0 & SLOT_ROLE_MASK) as usize >= SEMANTIC_COLOR_COUNT
    }

    /// Returns `true` when this slot is bound to a valid semantic color role.
    #[inline]
    pub const fn is_some(self) -> bool {
        !self.is_none()
    }

    /// Returns the bound semantic color role index (`0..SEMANTIC_COLOR_COUNT`), if any.
    #[inline]
    pub const fn role_index(self) -> Option<u8> {
        let idx = (self.0 & SLOT_ROLE_MASK) as u8;
        if (idx as usize) < SEMANTIC_COLOR_COUNT {
            Some(idx)
        } else {
            None
        }
    }

    /// Returns the explicit alpha multiplier (`0..=255`) when an alpha modifier is attached.
    #[inline]
    pub const fn alpha_u8(self) -> Option<u8> {
        if self.is_some() && (self.0 & SLOT_ALPHA_FLAG) != 0 {
            Some((self.0 >> 8) as u8)
        } else {
            None
        }
    }

    /// Resolves this slot against `palette` with zero heap allocations.
    #[inline]
    pub const fn resolve(self, palette: &[ColorRgba; SEMANTIC_COLOR_COUNT]) -> Option<ColorRgba> {
        let idx = (self.0 & SLOT_ROLE_MASK) as usize;
        if idx >= SEMANTIC_COLOR_COUNT {
            return None;
        }
        let mut c = palette[idx];
        if (self.0 & SLOT_ALPHA_FLAG) != 0 {
            let a_scale = self.0 >> 8;
            c.a = ((c.a as u16 * a_scale + 127) / 255) as u8;
        }
        Some(c)
    }
}

/// Compact 8-byte per-node semantic color bindings (`Copy`, stored sparsely in [`super::TokenTable`]).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct SemanticColorBindings {
    /// Semantic binding for `Visual::background`.
    pub background: SemanticColorSlot,
    /// Semantic binding for `Typography::color`.
    pub text_color: SemanticColorSlot,
    /// Semantic binding for `Visual::border_color`.
    pub border_color: SemanticColorSlot,
    /// Semantic binding for `Visual::outline_color`.
    pub outline_color: SemanticColorSlot,
}

impl SemanticColorBindings {
    /// Empty bindings (all four channels unbound).
    pub const EMPTY: Self = Self {
        background: SemanticColorSlot::NONE,
        text_color: SemanticColorSlot::NONE,
        border_color: SemanticColorSlot::NONE,
        outline_color: SemanticColorSlot::NONE,
    };

    /// Returns `true` when none of the four channels are bound to a semantic color role.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.background.is_none()
            && self.text_color.is_none()
            && self.border_color.is_none()
            && self.outline_color.is_none()
    }
}

/// Sanitizes an optional theme attribute identifier to strictly safe ASCII `[A-Za-z0-9_-]`
/// characters (clamped to [`MAX_THEME_ATTR_ID_LEN`]), preventing CSS selector or HTML attribute
/// injection in `data-nv-theme="..."`.
pub fn sanitize_theme_attr_id(raw: &str) -> Option<String> {
    let mut out = String::with_capacity(raw.len().min(MAX_THEME_ATTR_ID_LEN));
    for b in raw.bytes() {
        if out.len() >= MAX_THEME_ATTR_ID_LEN {
            break;
        }
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' {
            out.push(b as char);
        }
    }
    if out.is_empty() { None } else { Some(out) }
}
