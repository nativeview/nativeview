//! Built-in semantic token enums with dense `#[repr(u8)]` indices for O(1) array lookups.

use super::TokenId;

/// Built-in semantic color roles paired across surfaces, controls, status tones, and borders.
///
/// Every variant has a dense `u8` index (`0..Self::COUNT`) for O(1) lookup in
/// [`super::ThemeValues::colors`].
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
        match name {
            "background" => Some(Self::Background),
            "foreground" => Some(Self::Foreground),
            "surface" => Some(Self::Surface),
            "surface-foreground" | "surface_foreground" => Some(Self::SurfaceForeground),
            "card" => Some(Self::Card),
            "card-foreground" | "card_foreground" => Some(Self::CardForeground),
            "popover" => Some(Self::Popover),
            "popover-foreground" | "popover_foreground" => Some(Self::PopoverForeground),
            "sunken" => Some(Self::Sunken),
            "muted" => Some(Self::Muted),
            "muted-foreground" | "muted_foreground" => Some(Self::MutedForeground),
            "subtle" => Some(Self::Subtle),
            "subtle-foreground" | "subtle_foreground" => Some(Self::SubtleForeground),
            "primary" => Some(Self::Primary),
            "primary-foreground" | "primary_foreground" => Some(Self::PrimaryForeground),
            "secondary" => Some(Self::Secondary),
            "secondary-foreground" | "secondary_foreground" => Some(Self::SecondaryForeground),
            "accent" => Some(Self::Accent),
            "accent-foreground" | "accent_foreground" => Some(Self::AccentForeground),
            "destructive" => Some(Self::Destructive),
            "destructive-foreground" | "destructive_foreground" => {
                Some(Self::DestructiveForeground)
            }
            "destructive-subtle" | "destructive_subtle" => Some(Self::DestructiveSubtle),
            "destructive-border" | "destructive_border" => Some(Self::DestructiveBorder),
            "destructive-text" | "destructive_text" => Some(Self::DestructiveText),
            "success" => Some(Self::Success),
            "success-foreground" | "success_foreground" => Some(Self::SuccessForeground),
            "success-subtle" | "success_subtle" => Some(Self::SuccessSubtle),
            "success-border" | "success_border" => Some(Self::SuccessBorder),
            "success-text" | "success_text" => Some(Self::SuccessText),
            "warning" => Some(Self::Warning),
            "warning-foreground" | "warning_foreground" => Some(Self::WarningForeground),
            "warning-subtle" | "warning_subtle" => Some(Self::WarningSubtle),
            "warning-border" | "warning_border" => Some(Self::WarningBorder),
            "warning-text" | "warning_text" => Some(Self::WarningText),
            "info" => Some(Self::Info),
            "info-foreground" | "info_foreground" => Some(Self::InfoForeground),
            "info-subtle" | "info_subtle" => Some(Self::InfoSubtle),
            "info-border" | "info_border" => Some(Self::InfoBorder),
            "info-text" | "info_text" => Some(Self::InfoText),
            "border" => Some(Self::Border),
            "border-subtle" | "border_subtle" => Some(Self::BorderSubtle),
            "border-strong" | "border_strong" => Some(Self::BorderStrong),
            "input" => Some(Self::Input),
            "ring" => Some(Self::Ring),
            _ => None,
        }
    }

    /// Deterministic compile-time [`TokenId`] for this semantic color role.
    #[inline]
    pub const fn token_id(self) -> TokenId {
        TokenId::of(self.as_str())
    }
}

/// Built-in semantic corner-radius scale derived from [`super::ThemeValues::base_radius`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SemanticRadius {
    /// Sharp `0px` corners.
    None = 0,
    /// Extra-small corner radius.
    Xs = 1,
    /// Small corner radius.
    Sm = 2,
    /// Medium corner radius.
    Md = 3,
    /// Large corner radius (matches `base_radius`).
    Lg = 4,
    /// Extra-large corner radius.
    Xl = 5,
    /// 2× extra-large corner radius (`2xl`).
    Xl2 = 6,
    /// 3× extra-large corner radius (`3xl`).
    Xl3 = 7,
    /// Full pill / circle radius (`9999px`).
    Full = 8,
}

impl SemanticRadius {
    /// Total number of semantic radius steps.
    pub const COUNT: usize = 9;

    /// All semantic radius steps in index order.
    pub const ALL: [Self; Self::COUNT] = [
        Self::None,
        Self::Xs,
        Self::Sm,
        Self::Md,
        Self::Lg,
        Self::Xl,
        Self::Xl2,
        Self::Xl3,
        Self::Full,
    ];

    /// Dense array index (`0..Self::COUNT`).
    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// Canonical token name (`"none"`, `"xs"`, ..., `"2xl"`, `"3xl"`, `"full"`).
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Xs => "xs",
            Self::Sm => "sm",
            Self::Md => "md",
            Self::Lg => "lg",
            Self::Xl => "xl",
            Self::Xl2 => "2xl",
            Self::Xl3 => "3xl",
            Self::Full => "full",
        }
    }

    /// Parses a semantic radius name.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "none" => Some(Self::None),
            "xs" => Some(Self::Xs),
            "sm" => Some(Self::Sm),
            "md" => Some(Self::Md),
            "lg" => Some(Self::Lg),
            "xl" => Some(Self::Xl),
            "2xl" | "xl2" => Some(Self::Xl2),
            "3xl" | "xl3" => Some(Self::Xl3),
            "full" => Some(Self::Full),
            _ => None,
        }
    }
}

/// Built-in semantic typography scale steps (`text-xs` through `text-4xl`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SemanticTextSize {
    /// Extra-small text (`12px`).
    Xs = 0,
    /// Small text (`14px`).
    Sm = 1,
    /// Base body text (`16px`).
    Base = 2,
    /// Large text (`18px`).
    Lg = 3,
    /// Extra-large text (`20px`).
    Xl = 4,
    /// 2× extra-large heading (`24px`).
    Xl2 = 5,
    /// 3× extra-large heading (`30px`).
    Xl3 = 6,
    /// 4× extra-large display heading (`36px`).
    Xl4 = 7,
}

impl SemanticTextSize {
    /// Total number of semantic text-size steps.
    pub const COUNT: usize = 8;

    /// All semantic text-size steps in index order.
    pub const ALL: [Self; Self::COUNT] = [
        Self::Xs,
        Self::Sm,
        Self::Base,
        Self::Lg,
        Self::Xl,
        Self::Xl2,
        Self::Xl3,
        Self::Xl4,
    ];

    /// Dense array index (`0..Self::COUNT`).
    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// Canonical token name (`"xs"`, `"sm"`, `"base"`, ..., `"4xl"`).
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Xs => "xs",
            Self::Sm => "sm",
            Self::Base => "base",
            Self::Lg => "lg",
            Self::Xl => "xl",
            Self::Xl2 => "2xl",
            Self::Xl3 => "3xl",
            Self::Xl4 => "4xl",
        }
    }

    /// Parses a semantic text-size name.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "xs" => Some(Self::Xs),
            "sm" => Some(Self::Sm),
            "base" => Some(Self::Base),
            "lg" => Some(Self::Lg),
            "xl" => Some(Self::Xl),
            "2xl" | "xl2" => Some(Self::Xl2),
            "3xl" | "xl3" => Some(Self::Xl3),
            "4xl" | "xl4" => Some(Self::Xl4),
            _ => None,
        }
    }
}

/// Built-in elevation shadow steps (`shadow-none` through `shadow-xl`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SemanticShadow {
    /// No drop shadow.
    None = 0,
    /// Extra-small hairline shadow.
    Xs = 1,
    /// Small card shadow.
    Sm = 2,
    /// Medium raised surface shadow.
    Md = 3,
    /// Large popover/dropdown shadow.
    Lg = 4,
    /// Extra-large modal/dialog shadow.
    Xl = 5,
}

impl SemanticShadow {
    /// Total number of semantic shadow levels.
    pub const COUNT: usize = 6;

    /// All semantic shadow levels in index order.
    pub const ALL: [Self; Self::COUNT] = [
        Self::None,
        Self::Xs,
        Self::Sm,
        Self::Md,
        Self::Lg,
        Self::Xl,
    ];

    /// Dense array index (`0..Self::COUNT`).
    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// Canonical token name (`"none"`, `"xs"`, `"sm"`, `"md"`, `"lg"`, `"xl"`).
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Xs => "xs",
            Self::Sm => "sm",
            Self::Md => "md",
            Self::Lg => "lg",
            Self::Xl => "xl",
        }
    }

    /// Parses a semantic shadow name.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "none" => Some(Self::None),
            "xs" => Some(Self::Xs),
            "sm" => Some(Self::Sm),
            "md" => Some(Self::Md),
            "lg" => Some(Self::Lg),
            "xl" => Some(Self::Xl),
            _ => None,
        }
    }
}

/// Physical edge for OS safe-area insets (`env(safe-area-inset-*)`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SafeAreaEdge {
    /// Top safe-area inset (status bar / notch / Dynamic Island).
    Top = 0,
    /// Right safe-area inset (landscape cutout).
    Right = 1,
    /// Bottom safe-area inset (home indicator).
    Bottom = 2,
    /// Left safe-area inset (landscape cutout).
    Left = 3,
}

impl SafeAreaEdge {
    /// Total number of safe-area edges.
    pub const COUNT: usize = 4;

    /// All safe-area edges in `[Top, Right, Bottom, Left]` order.
    pub const ALL: [Self; Self::COUNT] = [Self::Top, Self::Right, Self::Bottom, Self::Left];

    /// Dense index into `[f32; 4]` safe-area arrays (`[top, right, bottom, left]`).
    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// Canonical edge name (`"top"`, `"right"`, `"bottom"`, `"left"`).
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Right => "right",
            Self::Bottom => "bottom",
            Self::Left => "left",
        }
    }

    /// Parses a safe-area edge name.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "top" => Some(Self::Top),
            "right" => Some(Self::Right),
            "bottom" => Some(Self::Bottom),
            "left" => Some(Self::Left),
            _ => None,
        }
    }
}
