//! Pure state model, URL security presets, and `nv.link` target/rel options for the Linking showcase.

use nativeview_linking::{
    is_safe_external_link_url, validate_linking_url, LinkRel, LinkTarget,
};

/// Selectable URL scenario exercising single-source validation and Direct-FFI scheme handling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UrlPreset {
    pub test_id: &'static str,
    pub label: &'static str,
    pub url: &'static str,
    pub summary: &'static str,
}

/// Built-in URL scenarios spanning safe external links, custom deep links, and blocked schemes.
pub const URL_PRESETS: [UrlPreset; 4] = [
    UrlPreset {
        test_id: "preset-https",
        label: "Docs (https)",
        url: "https://nativeview.org/docs",
        summary: "Safe external HTTPS URL allowed on every platform.",
    },
    UrlPreset {
        test_id: "preset-mailto",
        label: "Support (mailto)",
        url: "mailto:hello@nativeview.org",
        summary: "Safe external mailto: link allowed across native and Web.",
    },
    UrlPreset {
        test_id: "preset-deeplink",
        label: "Deep Link (nv://)",
        url: "nv://workspace/item/42",
        summary: "Valid custom app scheme (allowed on native hosts; non-external on Web).",
    },
    UrlPreset {
        test_id: "preset-blocked",
        label: "Blocked (javascript:)",
        url: "javascript:alert(1)",
        summary: "Rejected by single-source URL validation and sanitized out of <a href>.",
    },
];

/// Pre-seeded inbox deep link used by standalone desktop preview and smoke runs.
pub const DEMO_INBOX_URL: &str = "nv://inbox/welcome-42";

/// Selectable `nv.link` browsing context targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetChoice {
    Blank,
    Self_,
    Parent,
}

impl TargetChoice {
    pub const ALL: [Self; 3] = [Self::Blank, Self::Self_, Self::Parent];

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::Blank => "target-blank",
            Self::Self_ => "target-self",
            Self::Parent => "target-parent",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Blank => "_blank",
            Self::Self_ => "_self",
            Self::Parent => "_parent",
        }
    }

    #[must_use]
    pub const fn to_link_target(self) -> LinkTarget {
        match self {
            Self::Blank => LinkTarget::Blank,
            Self::Self_ => LinkTarget::Self_,
            Self::Parent => LinkTarget::Parent,
        }
    }
}

/// Selectable `nv.link` relationship flag presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelChoice {
    SafeExternal,
    NoFollow,
}

impl RelChoice {
    pub const ALL: [Self; 2] = [Self::SafeExternal, Self::NoFollow];

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::SafeExternal => "rel-safe",
            Self::NoFollow => "rel-nofollow",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::SafeExternal => "noopener noreferrer",
            Self::NoFollow => "nofollow",
        }
    }

    #[must_use]
    pub const fn to_link_rel(self) -> LinkRel {
        match self {
            Self::SafeExternal => LinkRel::NOOPENER.union(LinkRel::NOREFERRER),
            Self::NoFollow => LinkRel::NOFOLLOW,
        }
    }
}

/// Live Direct-FFI interaction readout displayed by `LinkingShowcaseApp`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkingReadout {
    pub last_action: String,
    pub last_check: String,
    pub last_drained: Option<String>,
    pub opened_count: u32,
    pub last_error: Option<String>,
}

impl Default for LinkingReadout {
    fn default() -> Self {
        Self {
            last_action: "Ready — select a URL preset and run a Direct-FFI check or open.".to_owned(),
            last_check: "Not checked yet".to_owned(),
            last_drained: None,
            opened_count: 0,
            last_error: None,
        }
    }
}

/// Summarizes single-source pure-Rust URL validation for `url`.
#[must_use]
pub fn contract_validation_label(url: &str) -> &'static str {
    if is_safe_external_link_url(url) {
        "Safe External URL"
    } else if let Ok(clean) = validate_linking_url(url)
        && clean
            .split(':')
            .next()
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case("nv"))
    {
        "Valid App Deep Link"
    } else {
        "Blocked Scheme"
    }
}
