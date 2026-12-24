//! CSS `font-family` stack resolution and runtime generic-family overrides.
//!
//! Stacks resolve strictly left-to-right per CSS Fonts Level 4: concrete families installed in
//! `fontdb` win in stack order, and generic keywords (`system-ui`, `sans-serif`, `serif`,
//! `monospace`, `ui-monospace`, …) win at their stack position whenever either an explicit
//! runtime [`GenericFamilyOverrides`] target or `fontdb`'s configured default for that generic
//! slot is installed. Generic keywords whose target is missing/uninstalled never short-circuit
//! later installed families in the stack.

use cosmic_text::{fontdb, Family};

/// CSS generic font-family slots that can be bound to concrete family names at runtime
/// (for example, deterministic marketing/SVG exports binding `system-ui` and `sans-serif` to
/// `"Inter"` and `monospace` / `ui-monospace` to `"JetBrains Mono"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GenericFamily {
    /// `system-ui`, `-apple-system`, `BlinkMacSystemFont`, `ui-sans-serif`.
    SystemUi,
    /// `sans-serif`.
    SansSerif,
    /// `serif`, `ui-serif`.
    Serif,
    /// `monospace`.
    Monospace,
    /// `ui-monospace`.
    UiMonospace,
    /// `cursive`.
    Cursive,
    /// `fantasy`.
    Fantasy,
}

impl GenericFamily {
    const COUNT: usize = 7;

    #[inline]
    const fn index(self) -> usize {
        match self {
            Self::SystemUi => 0,
            Self::SansSerif => 1,
            Self::Serif => 2,
            Self::Monospace => 3,
            Self::UiMonospace => 4,
            Self::Cursive => 5,
            Self::Fantasy => 6,
        }
    }

    /// Maps this generic slot to the corresponding `cosmic_text::Family` fallback enum.
    #[inline]
    pub const fn to_cosmic_family(self) -> Family<'static> {
        match self {
            Self::SystemUi | Self::SansSerif => Family::SansSerif,
            Self::Serif => Family::Serif,
            Self::Monospace | Self::UiMonospace => Family::Monospace,
            Self::Cursive => Family::Cursive,
            Self::Fantasy => Family::Fantasy,
        }
    }

    /// Parses a trimmed, unquoted CSS generic family keyword (case-insensitive).
    #[inline]
    pub fn parse(token: &str) -> Option<Self> {
        const MAP: &[(&str, GenericFamily)] = &[
            ("system-ui", GenericFamily::SystemUi),
            ("-apple-system", GenericFamily::SystemUi),
            ("blinkmacsystemfont", GenericFamily::SystemUi),
            ("ui-sans-serif", GenericFamily::SystemUi),
            ("sans-serif", GenericFamily::SansSerif),
            ("serif", GenericFamily::Serif),
            ("ui-serif", GenericFamily::Serif),
            ("monospace", GenericFamily::Monospace),
            ("ui-monospace", GenericFamily::UiMonospace),
            ("cursive", GenericFamily::Cursive),
            ("fantasy", GenericFamily::Fantasy),
        ];
        MAP.iter()
            .find_map(|&(k, g)| token.eq_ignore_ascii_case(k).then_some(g))
    }
}

/// Fixed-size runtime table mapping [`GenericFamily`] slots to concrete family names
/// (zero allocations on lookup).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct GenericFamilyOverrides {
    slots: [Option<String>; GenericFamily::COUNT],
}

impl GenericFamilyOverrides {
    /// Empty override table (all generic keywords fall back to `fontdb` defaults).
    pub const EMPTY: Self = Self {
        slots: [None, None, None, None, None, None, None],
    };

    /// Binds `generic` to `family_name` (empty/whitespace names clear the slot).
    pub fn set(&mut self, generic: GenericFamily, family_name: impl Into<String>) {
        let name = family_name.into();
        let trimmed = name.trim();
        self.slots[generic.index()] = if trimmed.is_empty() {
            None
        } else if trimmed.len() == name.len() {
            Some(name)
        } else {
            Some(trimmed.to_owned())
        };
    }

    /// Clears any explicit override for `generic`.
    #[inline]
    pub fn clear(&mut self, generic: GenericFamily) {
        self.slots[generic.index()] = None;
    }

    /// Returns the explicit family name bound to `generic`, if any.
    #[inline]
    pub fn get(&self, generic: GenericFamily) -> Option<&str> {
        self.slots[generic.index()].as_deref()
    }

    /// Returns `true` if no runtime generic overrides are installed.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(Option::is_none)
    }
}

/// Strips one matching pair of outer single or double quotes from a trimmed CSS font-family token.
#[inline]
pub(crate) fn unquote_family_token(raw: &str) -> &str {
    let t = raw.trim();
    if t.len() >= 2
        && ((t.starts_with('"') && t.ends_with('"'))
            || (t.starts_with('\'') && t.ends_with('\'')))
    {
        t[1..t.len() - 1].trim()
    } else {
        t
    }
}

/// Returns `true` when `db` contains at least one face matching `family` (ASCII case-insensitive).
#[inline]
pub(crate) fn db_has_family(db: &fontdb::Database, family: &str) -> bool {
    db.faces()
        .any(|face| face.families.iter().any(|(name, _)| name.eq_ignore_ascii_case(family)))
}

/// Converts a `cosmic_text::Family` into the matching `fontdb::Family`.
#[inline]
pub(crate) fn cosmic_to_db_family(family: Family<'_>) -> fontdb::Family<'_> {
    match family {
        Family::Serif => fontdb::Family::Serif,
        Family::SansSerif => fontdb::Family::SansSerif,
        Family::Cursive => fontdb::Family::Cursive,
        Family::Fantasy => fontdb::Family::Fantasy,
        Family::Monospace => fontdb::Family::Monospace,
        Family::Name(n) => fontdb::Family::Name(n),
    }
}

/// Returns `true` when `db`'s configured default family for `generic` is non-empty and installed
/// in `db`.
#[inline]
pub(crate) fn db_has_generic_default(db: &fontdb::Database, generic: GenericFamily) -> bool {
    let db_fam = cosmic_to_db_family(generic.to_cosmic_family());
    let default_name = db.family_name(&db_fam);
    !default_name.is_empty() && db_has_family(db, default_name)
}

/// Resolves a comma-separated CSS `font-family` stack left-to-right against `db` and optional
/// runtime [`GenericFamilyOverrides`]:
///
/// 1. Concrete family tokens installed in `db` (case-insensitive) win in stack order.
/// 2. Generic keywords (`system-ui`, `sans-serif`, `serif`, `monospace`, `ui-monospace`, …)
///    with an explicit runtime override installed in `db` win immediately at their stack position.
/// 3. Generic keywords without an explicit override win at their stack position when `db`'s
///    configured default family for that generic slot is installed (preserving OS `system-ui`
///    such as macOS `"System Font"`, Windows `"Segoe UI"`, and Linux `"Noto Sans"`/`"DejaVu Sans"`
///    ahead of later fallbacks like `"Helvetica Neue"` or `"Arial"`).
/// 4. Generic keywords whose target family is missing/uninstalled are recorded as fallback
///    without short-circuiting later installed concrete families in the stack.
/// 5. If no token matched an installed family, returns the first encountered generic family
///    (or [`Family::SansSerif`] if none was present).
pub fn resolve_css_font_family_with_overrides<'a>(
    db: &fontdb::Database,
    overrides: &'a GenericFamilyOverrides,
    raw: &'a str,
) -> Family<'a> {
    let mut first_generic: Option<Family<'static>> = None;
    for token in raw
        .split(',')
        .map(unquote_family_token)
        .filter(|s| !s.is_empty())
    {
        if let Some(generic) = GenericFamily::parse(token) {
            if let Some(mapped) = overrides.get(generic) {
                if db_has_family(db, mapped) {
                    return Family::Name(mapped);
                }
            } else if db_has_generic_default(db, generic) {
                return generic.to_cosmic_family();
            }
            if first_generic.is_none() {
                first_generic = Some(generic.to_cosmic_family());
            }
            continue;
        }
        if db_has_family(db, token) {
            return Family::Name(token);
        }
    }
    first_generic.unwrap_or(Family::SansSerif)
}

/// Resolves a comma-separated CSS `font-family` stack left-to-right against `db` with no runtime
/// generic overrides.
///
/// The first concrete or generic token whose target family is installed in `db` wins; uninstalled
/// generic defaults never short-circuit later installed families. When no token matches, returns
/// the first generic keyword in the stack (or [`Family::SansSerif`]).
#[inline]
pub fn resolve_css_font_family<'a>(db: &fontdb::Database, raw: &'a str) -> Family<'a> {
    resolve_css_font_family_with_overrides(db, &GenericFamilyOverrides::EMPTY, raw)
}
