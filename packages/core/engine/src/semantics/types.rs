//! Query filter & diagnostic error types (`TextMatch`, `RoleQuery`, `SemanticQueryError`) for
//! `nativeview-tables::semantics_query`.

use core::fmt;

use nativeview_abi::NodeId;

use nativeview_tables::tables::{AriaRole, AriaTriState};

/// Zero-allocation text/name matcher for semantic queries (zero regex dependency).
///
/// `IgnoreCase` / `ContainsIgnoreCase` compare Unicode lowercase mappings (`char::to_lowercase`,
/// so `"Ä"` matches `"ä"`), without locale-specific tailoring (e.g. Turkish dotless `ı`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextMatch<'a> {
    /// Exact byte-for-byte UTF-8 match.
    Exact(&'a str),
    /// Case-sensitive substring match.
    Contains(&'a str),
    /// Unicode case-folded exact match.
    IgnoreCase(&'a str),
    /// Unicode case-folded substring match.
    ContainsIgnoreCase(&'a str),
    /// Wildcard matching any string (including empty).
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
            Self::IgnoreCase(needle) => folded(candidate).eq(folded(needle)),
            Self::ContainsIgnoreCase(needle) => {
                needle.is_empty()
                    || candidate
                        .char_indices()
                        .any(|(i, _)| starts_with_folded(&candidate[i..], needle))
            }
        }
    }
}

#[inline]
fn folded(s: &str) -> impl Iterator<Item = char> + '_ {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(fold_lowercase_variant)
}

/// Unicode `CaseFolding.txt` common (`C`) mappings whose fold differs from `char::to_lowercase`
/// (final sigma, Greek symbol variants, long s, micro sign, ...), so e.g. `ΟΔΟΣ` matches `οδος`.
#[inline]
const fn fold_lowercase_variant(c: char) -> char {
    match c {
        'ς' => 'σ',
        'ϐ' => 'β',
        'ϑ' => 'θ',
        'ϕ' => 'φ',
        'ϖ' => 'π',
        'ϰ' => 'κ',
        'ϱ' => 'ρ',
        'ϵ' => 'ε',
        'ſ' => 's',
        'µ' => 'μ',
        '\u{0345}' | '\u{1FBE}' => 'ι',
        'ẛ' => 'ṡ',
        other => other,
    }
}

/// `true` when the lowercase mapping of `hay` starts with that of `needle` (zero allocations).
#[inline]
fn starts_with_folded(hay: &str, needle: &str) -> bool {
    let mut hay = folded(hay);
    folded(needle).all(|n| hay.next() == Some(n))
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
    /// Required WAI-ARIA role to match.
    pub role: AriaRole,
    /// Accessible name predicate (defaults to [`TextMatch::Any`]).
    pub name: TextMatch<'a>,
    /// Optional heading level filter (`1..=6`).
    pub level: Option<u8>,
    /// Optional `aria-checked` tri-state filter.
    pub checked: Option<AriaTriState>,
    /// Optional `aria-pressed` tri-state filter.
    pub pressed: Option<AriaTriState>,
    /// Optional `aria-selected` tri-state filter.
    pub selected: Option<AriaTriState>,
    /// Optional `aria-expanded` tri-state filter.
    pub expanded: Option<AriaTriState>,
    /// Optional effective disabled-state filter.
    pub disabled: Option<bool>,
    /// Whether to include `aria-hidden` / `visibility: hidden` / inert nodes.
    pub include_hidden: bool,
}

impl<'a> RoleQuery<'a> {
    /// Creates a new role query matching any accessible node with `role`.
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

    /// Filters matches by computed accessible name.
    #[inline]
    pub fn name(mut self, name: impl Into<TextMatch<'a>>) -> Self {
        self.name = name.into();
        self
    }

    /// Filters matches by `aria-level`.
    #[inline]
    pub const fn level(mut self, level: u8) -> Self {
        self.level = Some(level);
        self
    }

    /// Filters matches by `aria-checked` state.
    #[inline]
    pub const fn checked(mut self, checked: AriaTriState) -> Self {
        self.checked = Some(checked);
        self
    }

    /// Filters matches by `aria-pressed` state.
    #[inline]
    pub const fn pressed(mut self, pressed: AriaTriState) -> Self {
        self.pressed = Some(pressed);
        self
    }

    /// Filters matches by `aria-selected` state.
    #[inline]
    pub const fn selected(mut self, selected: AriaTriState) -> Self {
        self.selected = Some(selected);
        self
    }

    /// Filters matches by `aria-expanded` state.
    #[inline]
    pub const fn expanded(mut self, expanded: AriaTriState) -> Self {
        self.expanded = Some(expanded);
        self
    }

    /// Filters matches by effective disabled state.
    #[inline]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = Some(disabled);
        self
    }

    /// Controls whether hidden or inert nodes are included in the search.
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
    /// Zero accessible elements satisfied the query.
    NotFound {
        /// Human-readable description of the query that matched nothing.
        query: String,
        /// Testing-Library-style summary of visible roles and names in the tree.
        tree_summary: String,
    },
    /// More than one accessible element satisfied a strict single-match query.
    MultipleMatches {
        /// Human-readable description of the ambiguous query.
        query: String,
        /// All matching node IDs in document order.
        matches: Vec<NodeId>,
        /// Testing-Library-style summary of visible roles and names in the tree.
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
