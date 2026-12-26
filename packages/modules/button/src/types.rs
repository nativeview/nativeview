//! Shared `WordEnum` vocabularies for [`crate::Button`] and [`crate::Pressable`].

use core::fmt;

use nativeview_store::WordEnum;

/// Visual emphasis hierarchy for native and styled buttons.
///
/// # Examples
///
/// ```rust
/// use nativeview_button::ButtonVariant;
///
/// assert_eq!(ButtonVariant::default(), ButtonVariant::Primary);
/// assert_eq!(ButtonVariant::Destructive.keyword(), "destructive");
/// assert_eq!(ButtonVariant::parse("OUTLINE"), Some(ButtonVariant::Outline));
/// ```
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum ButtonVariant {
    /// High-emphasis solid accent fill.
    #[default]
    Primary = 0,
    /// Medium-emphasis subtle filled surface.
    Secondary = 1,
    /// Low-emphasis borderless transparent button.
    Ghost = 2,
    /// High-emphasis danger tone for destructive actions.
    Destructive = 3,
    /// Transparent surface with a visible border outline.
    Outline = 4,
    /// Translucent Liquid Glass interactive button surface.
    Glass = 5,
}

nativeview_abi::impl_variant_cases!(
    ButtonVariant => Primary, Secondary, Ghost, Destructive, Outline, Glass
);

impl ButtonVariant {
    /// Canonical lowercase token used in HTML `data-nv-button-variant` and diagnostics.
    #[inline]
    pub const fn keyword(self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Secondary => "secondary",
            Self::Ghost => "ghost",
            Self::Destructive => "destructive",
            Self::Outline => "outline",
            Self::Glass => "glass",
        }
    }

    /// Parses a variant keyword (case-insensitive, trimmed).
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("primary") {
            Some(Self::Primary)
        } else if s.eq_ignore_ascii_case("secondary") {
            Some(Self::Secondary)
        } else if s.eq_ignore_ascii_case("ghost") {
            Some(Self::Ghost)
        } else if s.eq_ignore_ascii_case("destructive") {
            Some(Self::Destructive)
        } else if s.eq_ignore_ascii_case("outline") {
            Some(Self::Outline)
        } else if s.eq_ignore_ascii_case("glass") {
            Some(Self::Glass)
        } else {
            None
        }
    }
}

impl fmt::Display for ButtonVariant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.keyword())
    }
}

/// Control sizing tokens for buttons.
///
/// # Examples
///
/// ```rust
/// use nativeview_button::ButtonSize;
///
/// assert_eq!(ButtonSize::default(), ButtonSize::Md);
/// assert_eq!(ButtonSize::Sm.keyword(), "sm");
/// assert_eq!(ButtonSize::parse("LG"), Some(ButtonSize::Lg));
/// ```
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum ButtonSize {
    /// Compact control size for dense toolbars and inline actions.
    Sm = 0,
    /// Standard default control size.
    #[default]
    Md = 1,
    /// Prominent large control size for primary calls to action.
    Lg = 2,
}

nativeview_abi::impl_variant_cases!(ButtonSize => Sm, Md, Lg);

impl ButtonSize {
    /// Canonical lowercase token used in HTML `data-nv-button-size` and diagnostics.
    #[inline]
    pub const fn keyword(self) -> &'static str {
        match self {
            Self::Sm => "sm",
            Self::Md => "md",
            Self::Lg => "lg",
        }
    }

    /// Parses a size keyword (case-insensitive, trimmed).
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("sm") {
            Some(Self::Sm)
        } else if s.eq_ignore_ascii_case("md") {
            Some(Self::Md)
        } else if s.eq_ignore_ascii_case("lg") {
            Some(Self::Lg)
        } else {
            None
        }
    }
}

impl fmt::Display for ButtonSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.keyword())
    }
}

/// Form submission role of a button (`<button type="...">`).
///
/// # Examples
///
/// ```rust
/// use nativeview_button::ButtonRole;
///
/// assert_eq!(ButtonRole::default(), ButtonRole::Button);
/// assert_eq!(ButtonRole::Submit.keyword(), "submit");
/// assert_eq!(ButtonRole::parse("reset"), Some(ButtonRole::Reset));
/// ```
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum ButtonRole {
    /// Standard action button (`type="button"`).
    #[default]
    Button = 0,
    /// Form submission button (`type="submit"`).
    Submit = 1,
    /// Form reset button (`type="reset"`).
    Reset = 2,
}

impl ButtonRole {
    /// Canonical WHATWG HTML `<button type="...">` keyword.
    #[inline]
    pub const fn keyword(self) -> &'static str {
        match self {
            Self::Button => "button",
            Self::Submit => "submit",
            Self::Reset => "reset",
        }
    }

    /// Parses an HTML `<button type="...">` token (case-insensitive, trimmed).
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("button") {
            Some(Self::Button)
        } else if s.eq_ignore_ascii_case("submit") {
            Some(Self::Submit)
        } else if s.eq_ignore_ascii_case("reset") {
            Some(Self::Reset)
        } else {
            None
        }
    }
}

impl fmt::Display for ButtonRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.keyword())
    }
}
