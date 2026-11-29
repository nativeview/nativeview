//! Query filter & diagnostic error types (`TextMatch`, `RoleQuery`, `SemanticQueryError`) for
//! `nve-tables::semantics_query`.

use core::fmt;

use nve_abi::NodeId;

use crate::tables::{AriaRole, AriaTriState};

/// Zero-allocation text/name matcher for semantic queries (zero regex dependency).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextMatch<'a> {
    Exact(&'a str),
    Contains(&'a str),
    IgnoreCase(&'a str),
    ContainsIgnoreCase(&'a str),
    Any,
}

impl<'a> TextMatch<'a> {
    /// Returns `true` when `candidate` satisfies this matcher (zero heap allocations).
    #[inline]
    pub fn matches(self, candidate: &str) -> bool {
        match self {
            Self::Any => true,
            Self::Exact(needle) => candidate == needle,
            Self::Contains(needle) => candidate.contains(needle),
            Self::IgnoreCase(needle) => candidate.eq_ignore_ascii_case(needle),
            Self::ContainsIgnoreCase(needle) => {
                let nb = needle.as_bytes();
                if nb.is_empty() {
                    return true;
                }
                candidate
                    .as_bytes()
                    .windows(nb.len())
                    .any(|w| w.eq_ignore_ascii_case(nb))
            }
        }
    }
}

impl<'a> From<&'a str> for TextMatch<'a> {
    #[inline]
    fn from(value: &'a str) -> Self {
        Self::Exact(value)
    }
}

impl<'a> From<Option<&'a str>> for TextMatch<'a> {
    #[inline]
    fn from(value: Option<&'a str>) -> Self {
        match value {
            Some(s) => Self::Exact(s),
            None => Self::Any,
        }
    }
}

impl fmt::Display for TextMatch<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exact(s) => write!(f, "{s:?}"),
            Self::Contains(s) => write!(f, "contains({s:?})"),
            Self::IgnoreCase(s) => write!(f, "ignore_case({s:?})"),
            Self::ContainsIgnoreCase(s) => write!(f, "contains_ignore_case({s:?})"),
            Self::Any => f.write_str("*"),
        }
    }
}

/// Filter criteria for role-based semantic queries (`find_all_by_role`, `get_by_role_query`,
/// `visit_by_role`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoleQuery<'a> {
    pub role: AriaRole,
    pub name: TextMatch<'a>,
    pub level: Option<u8>,
    pub checked: Option<AriaTriState>,
    pub pressed: Option<AriaTriState>,
    pub selected: Option<AriaTriState>,
    pub expanded: Option<AriaTriState>,
    pub disabled: Option<bool>,
    pub include_hidden: bool,
}

impl<'a> RoleQuery<'a> {
    #[inline]
    pub const fn new(role: AriaRole) -> Self {
        Self {
            role,
            name: TextMatch::Any,
            level: None,
            checked: None,
            pressed: None,
            selected: None,
            expanded: None,
            disabled: None,
            include_hidden: false,
        }
    }

    #[inline]
    pub fn name(mut self, name: impl Into<TextMatch<'a>>) -> Self {
        self.name = name.into();
        self
    }

    #[inline]
    pub const fn level(mut self, level: u8) -> Self {
        self.level = Some(level);
        self
    }

    #[inline]
    pub const fn checked(mut self, checked: AriaTriState) -> Self {
        self.checked = Some(checked);
        self
    }

    #[inline]
    pub const fn pressed(mut self, pressed: AriaTriState) -> Self {
        self.pressed = Some(pressed);
        self
    }

    #[inline]
    pub const fn selected(mut self, selected: AriaTriState) -> Self {
        self.selected = Some(selected);
        self
    }

    #[inline]
    pub const fn expanded(mut self, expanded: AriaTriState) -> Self {
        self.expanded = Some(expanded);
        self
    }

    #[inline]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = Some(disabled);
        self
    }

    #[inline]
    pub const fn include_hidden(mut self, include_hidden: bool) -> Self {
        self.include_hidden = include_hidden;
        self
    }
}

impl fmt::Display for RoleQuery<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "role={:?}", self.role.as_aria_str())?;
        if self.name != TextMatch::Any {
            write!(f, ", name={}", self.name)?;
        }
        if let Some(level) = self.level {
            write!(f, ", level={level}")?;
        }
        if let Some(checked) = self.checked {
            write!(f, ", checked={checked:?}")?;
        }
        if let Some(pressed) = self.pressed {
            write!(f, ", pressed={pressed:?}")?;
        }
        if let Some(selected) = self.selected {
            write!(f, ", selected={selected:?}")?;
        }
        if let Some(expanded) = self.expanded {
            write!(f, ", expanded={expanded:?}")?;
        }
        if let Some(disabled) = self.disabled {
            write!(f, ", disabled={disabled}")?;
        }
        if self.include_hidden {
            f.write_str(", include_hidden=true")?;
        }
        Ok(())
    }
}

/// Structured error returned by strict single-match queries (`get_by_role`, `get_by_role_query`),
/// including a Testing-Library-style summary of visible roles and names (zero `panic!`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SemanticQueryError {
    NotFound {
        query: String,
        tree_summary: String,
    },
    MultipleMatches {
        query: String,
        matches: Vec<NodeId>,
        tree_summary: String,
    },
}

impl fmt::Display for SemanticQueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound {
                query,
                tree_summary,
            } => write!(
                f,
                "Unable to find an accessible element matching ({query}).\n\nHere are the accessible roles:\n{tree_summary}"
            ),
            Self::MultipleMatches {
                query,
                matches,
                tree_summary,
            } => write!(
                f,
                "Found {} accessible elements matching ({query}): {matches:?}.\n\nHere are the accessible roles:\n{tree_summary}",
                matches.len()
            ),
        }
    }
}

impl std::error::Error for SemanticQueryError {}
