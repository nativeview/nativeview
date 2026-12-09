//! Single-sourced design-token identifier ([`TokenId`]) and built-in semantic color roles
//! ([`SemanticColor`]) shared across `nativeview-style`, `nativeview-style-syntax`, and
//! `nativeview-style-macros`.

use nativeview_abi::Key64;

/// Stable 64-bit compile-time design-token identifier backed by `const fn xxh64` ([`Key64`]).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct TokenId(pub Key64);

impl TokenId {
    /// Computes the deterministic compile-time [`TokenId`] for a token name (e.g.
    /// `TokenId::of("studio.sidebar")`).
    #[inline]
    pub const fn of(name: &'static str) -> Self {
        Self(Key64::of(name))
    }

    /// Computes a deterministic [`TokenId`] from a runtime string slice.
    #[inline]
    pub const fn from_str(name: &str) -> Self {
        Self(Key64::of(name))
    }

    /// Wraps a raw 64-bit hash value.
    #[inline]
    pub const fn from_raw(raw: u64) -> Self {
        Self(Key64(raw))
    }

    /// Returns the underlying raw 64-bit hash value.
    #[inline]
    pub const fn raw(self) -> u64 {
        self.0.0
    }
}

/// Built-in semantic color roles paired across surfaces, controls, status tones, and borders.
///
/// Every variant has a dense `u8` index (`0..Self::COUNT`) for O(1) lookup in theme tables.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SemanticColor {
    /// Outermost canvas background.
    Background = 0,
    /// Primary foreground ink on [`Self::Background`].
    Foreground = 1,
    /// Primary content surface.
    Surface = 2,
    /// Foreground ink on [`Self::Surface`].
    SurfaceForeground = 3,
    /// Raised card or panel background.
    Card = 4,
    /// Foreground ink on [`Self::Card`].
    CardForeground = 5,
    /// Floating overlay background (popovers, menus, dialogs).
    Popover = 6,
    /// Foreground ink on [`Self::Popover`].
    PopoverForeground = 7,
    /// Recessed well background (inputs, code blocks).
    Sunken = 8,
    /// Muted fill for secondary containers and disabled tracks.
    Muted = 9,
    /// Secondary muted foreground ink.
    MutedForeground = 10,
    /// Subtle control fill (chips, segmented tracks).
    Subtle = 11,
    /// Foreground ink on [`Self::Subtle`].
    SubtleForeground = 12,
    /// Primary brand accent solid fill.
    Primary = 13,
    /// Foreground ink painted on [`Self::Primary`].
    PrimaryForeground = 14,
    /// Secondary action fill.
    Secondary = 15,
    /// Foreground ink painted on [`Self::Secondary`].
    SecondaryForeground = 16,
    /// Hover/selected highlight fill.
    Accent = 17,
    /// Foreground ink painted on [`Self::Accent`].
    AccentForeground = 18,
    /// Destructive / danger solid fill.
    Destructive = 19,
    /// Foreground ink painted on [`Self::Destructive`].
    DestructiveForeground = 20,
    /// Tinted subtle destructive container fill.
    DestructiveSubtle = 21,
    /// Destructive container or control border.
    DestructiveBorder = 22,
    /// Readable destructive foreground ink on light/dark or subtle surfaces.
    DestructiveText = 23,
    /// Success solid fill.
    Success = 24,
    /// Foreground ink painted on [`Self::Success`].
    SuccessForeground = 25,
    /// Tinted subtle success container fill.
    SuccessSubtle = 26,
    /// Success container or control border.
    SuccessBorder = 27,
    /// Readable success foreground ink on light/dark or subtle surfaces.
    SuccessText = 28,
    /// Warning solid fill.
    Warning = 29,
    /// Foreground ink painted on [`Self::Warning`].
    WarningForeground = 30,
    /// Tinted subtle warning container fill.
    WarningSubtle = 31,
    /// Warning container or control border.
    WarningBorder = 32,
    /// Readable warning foreground ink on light/dark or subtle surfaces.
    WarningText = 33,
    /// Informational solid fill.
    Info = 34,
    /// Foreground ink painted on [`Self::Info`].
    InfoForeground = 35,
    /// Tinted subtle informational container fill.
    InfoSubtle = 36,
    /// Informational container or control border.
    InfoBorder = 37,
    /// Readable informational foreground ink on light/dark or subtle surfaces.
    InfoText = 38,
    /// Standard structural border.
    Border = 39,
    /// Faint divider hairline border.
    BorderSubtle = 40,
    /// High-visibility control boundary (WCAG 1.4.11 non-text contrast).
    BorderStrong = 41,
    /// Form input border.
    Input = 42,
    /// Keyboard focus ring color.
    Ring = 43,
}

impl SemanticColor {
    /// Total number of built-in semantic color roles.
    pub const COUNT: usize = 44;

    /// All built-in semantic color roles in index order.
    pub const ALL: [Self; Self::COUNT] = [
        Self::Background,
        Self::Foreground,
        Self::Surface,
        Self::SurfaceForeground,
        Self::Card,
        Self::CardForeground,
        Self::Popover,
        Self::PopoverForeground,
        Self::Sunken,
        Self::Muted,
        Self::MutedForeground,
        Self::Subtle,
        Self::SubtleForeground,
        Self::Primary,
        Self::PrimaryForeground,
        Self::Secondary,
        Self::SecondaryForeground,
        Self::Accent,
        Self::AccentForeground,
        Self::Destructive,
        Self::DestructiveForeground,
        Self::DestructiveSubtle,
        Self::DestructiveBorder,
        Self::DestructiveText,
        Self::Success,
        Self::SuccessForeground,
        Self::SuccessSubtle,
        Self::SuccessBorder,
        Self::SuccessText,
        Self::Warning,
        Self::WarningForeground,
        Self::WarningSubtle,
        Self::WarningBorder,
        Self::WarningText,
        Self::Info,
        Self::InfoForeground,
        Self::InfoSubtle,
        Self::InfoBorder,
        Self::InfoText,
        Self::Border,
        Self::BorderSubtle,
        Self::BorderStrong,
        Self::Input,
        Self::Ring,
    ];

    /// Dense array index (`0..Self::COUNT`).
    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// Canonical kebab-case token name (e.g. `"primary-foreground"`).
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Background => "background",
            Self::Foreground => "foreground",
            Self::Surface => "surface",
            Self::SurfaceForeground => "surface-foreground",
            Self::Card => "card",
            Self::CardForeground => "card-foreground",
            Self::Popover => "popover",
            Self::PopoverForeground => "popover-foreground",
            Self::Sunken => "sunken",
            Self::Muted => "muted",
            Self::MutedForeground => "muted-foreground",
            Self::Subtle => "subtle",
            Self::SubtleForeground => "subtle-foreground",
            Self::Primary => "primary",
            Self::PrimaryForeground => "primary-foreground",
            Self::Secondary => "secondary",
            Self::SecondaryForeground => "secondary-foreground",
            Self::Accent => "accent",
            Self::AccentForeground => "accent-foreground",
            Self::Destructive => "destructive",
            Self::DestructiveForeground => "destructive-foreground",
            Self::DestructiveSubtle => "destructive-subtle",
            Self::DestructiveBorder => "destructive-border",
            Self::DestructiveText => "destructive-text",
            Self::Success => "success",
            Self::SuccessForeground => "success-foreground",
            Self::SuccessSubtle => "success-subtle",
            Self::SuccessBorder => "success-border",
            Self::SuccessText => "success-text",
            Self::Warning => "warning",
            Self::WarningForeground => "warning-foreground",
            Self::WarningSubtle => "warning-subtle",
            Self::WarningBorder => "warning-border",
            Self::WarningText => "warning-text",
            Self::Info => "info",
            Self::InfoForeground => "info-foreground",
            Self::InfoSubtle => "info-subtle",
            Self::InfoBorder => "info-border",
            Self::InfoText => "info-text",
            Self::Border => "border",
            Self::BorderSubtle => "border-subtle",
            Self::BorderStrong => "border-strong",
            Self::Input => "input",
            Self::Ring => "ring",
        }
    }

    /// Parses a kebab-case or snake_case semantic color token name.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|role| eq_kebab_or_snake(role.as_str(), name))
    }

    /// Parses a canonical kebab-case semantic color token name (zero allocations).
    #[inline]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|role| role.as_str() == name)
    }

    /// Deterministic compile-time [`TokenId`] for this semantic color role.
    #[inline]
    pub const fn token_id(self) -> TokenId {
        TokenId::of(self.as_str())
    }
}

#[inline]
fn eq_kebab_or_snake(canonical_kebab: &str, input: &str) -> bool {
    let a = canonical_kebab.as_bytes();
    let b = input.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    a.iter()
        .zip(b.iter())
        .all(|(&ca, &cb)| ca == cb || (ca == b'-' && cb == b'_'))
}
