//! Built-in semantic token enums with dense `#[repr(u8)]` indices for O(1) array lookups.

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
        let canonical = match name {
            "xl2" => "2xl",
            "xl3" => "3xl",
            other => other,
        };
        Self::ALL.iter().copied().find(|r| r.as_str() == canonical)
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
        let canonical = match name {
            "xl2" => "2xl",
            "xl3" => "3xl",
            "xl4" => "4xl",
            other => other,
        };
        Self::ALL.iter().copied().find(|t| t.as_str() == canonical)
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
        Self::ALL.iter().copied().find(|s| s.as_str() == name)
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
        Self::ALL.iter().copied().find(|e| e.as_str() == name)
    }
}
