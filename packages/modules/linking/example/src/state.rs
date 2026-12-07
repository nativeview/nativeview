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

/// Selectable `nv.link` browsing context target option.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetOption {
    pub test_id: &'static str,
    pub label: &'static str,
    pub target: LinkTarget,
}

/// Built-in `nv.link` browsing context targets.
pub const TARGET_OPTIONS: [TargetOption; 3] = [
    TargetOption {
        test_id: "target-blank",
        label: "_blank",
        target: LinkTarget::Blank,
    },
    TargetOption {
        test_id: "target-self",
        label: "_self",
        target: LinkTarget::Self_,
    },
    TargetOption {
        test_id: "target-parent",
        label: "_parent",
        target: LinkTarget::Parent,
    },
];

/// Selectable `nv.link` relationship flag option.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RelOption {
    pub test_id: &'static str,
    pub label: &'static str,
    pub rel: LinkRel,
}

/// Built-in `nv.link` relationship flag presets.
pub const REL_OPTIONS: [RelOption; 2] = [
    RelOption {
        test_id: "rel-safe",
        label: "noopener noreferrer",
        rel: LinkRel::NOOPENER.union(LinkRel::NOREFERRER),
    },
    RelOption {
        test_id: "rel-nofollow",
        label: "nofollow",
        rel: LinkRel::NOFOLLOW,
    },
];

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
