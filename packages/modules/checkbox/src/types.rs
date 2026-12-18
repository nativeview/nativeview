//! Shared `WordEnum` vocabulary for [`crate::Checkbox`].

use core::fmt;

use nativeview_store::WordEnum;

/// Tri-state value for [`crate::Checkbox`] and UI checkbox components.
///
/// Eliminates invalid `(checked: true, indeterminate: true)` combinations and ensures
/// [`Self::Indeterminate`] always toggles to [`Self::Checked`] (`true`).
///
/// # Examples
///
/// ```rust
/// use nativeview_checkbox::CheckboxState;
///
/// assert_eq!(CheckboxState::default(), CheckboxState::Unchecked);
/// assert_eq!(CheckboxState::Indeterminate.as_aria_str(), "mixed");
/// assert_eq!(CheckboxState::Indeterminate.toggled(), CheckboxState::Checked);
/// assert_eq!(CheckboxState::from(true), CheckboxState::Checked);
/// ```
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum CheckboxState {
    /// Checkbox is unchecked (`aria-checked="false"`).
    #[default]
    Unchecked = 0,
    /// Checkbox is checked (`aria-checked="true"`).
    Checked = 1,
    /// Checkbox is in a partially selected mixed state (`aria-checked="mixed"`).
    Indeterminate = 2,
}

impl CheckboxState {
    /// Returns `true` only when the state is [`Self::Checked`].
    #[inline]
    pub const fn is_checked(self) -> bool {
        matches!(self, Self::Checked)
    }

    /// Returns `true` only when the state is [`Self::Indeterminate`].
    #[inline]
    pub const fn is_indeterminate(self) -> bool {
        matches!(self, Self::Indeterminate)
    }

    /// Next state of a tri-state toggle cycle: indeterminate → checked → unchecked → indeterminate.
    #[inline]
    pub const fn cycle_tri_state(self) -> Self {
        match self {
            Self::Indeterminate => Self::Checked,
            Self::Checked => Self::Unchecked,
            Self::Unchecked => Self::Indeterminate,
        }
    }

    /// Returns the ARIA `aria-checked` attribute token (`"false"`, `"true"`, or `"mixed"`).
    #[inline]
    pub const fn as_aria_str(self) -> &'static str {
        match self {
            Self::Unchecked => "false",
            Self::Checked => "true",
            Self::Indeterminate => "mixed",
        }
    }

    /// Canonical lowercase token used in `data-nv-checkbox-state` and diagnostics.
    #[inline]
    pub const fn keyword(self) -> &'static str {
        match self {
            Self::Unchecked => "unchecked",
            Self::Checked => "checked",
            Self::Indeterminate => "indeterminate",
        }
    }

    /// Parses a state keyword (case-insensitive, trimmed).
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("unchecked") || s.eq_ignore_ascii_case("false") {
            Some(Self::Unchecked)
        } else if s.eq_ignore_ascii_case("checked") || s.eq_ignore_ascii_case("true") {
            Some(Self::Checked)
        } else if s.eq_ignore_ascii_case("indeterminate") || s.eq_ignore_ascii_case("mixed") {
            Some(Self::Indeterminate)
        } else {
            None
        }
    }

    /// Canonical next boolean state on user toggle: `Indeterminate` and `Unchecked` advance to
    /// `true` (`Checked`); `Checked` advances to `false` (`Unchecked`).
    #[inline]
    pub const fn toggled_bool(self) -> bool {
        !matches!(self, Self::Checked)
    }

    /// Canonical next [`CheckboxState`] on user activation.
    #[inline]
    pub const fn toggled(self) -> Self {
        if self.toggled_bool() {
            Self::Checked
        } else {
            Self::Unchecked
        }
    }
}

impl From<bool> for CheckboxState {
    #[inline]
    fn from(v: bool) -> Self {
        if v {
            Self::Checked
        } else {
            Self::Unchecked
        }
    }
}

impl fmt::Display for CheckboxState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.keyword())
    }
}
