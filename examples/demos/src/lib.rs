//! Single-source interactive demo catalog for `nativeview.org/demos`, native Companion hosts,
//! and machine-readable exports (`llms.txt` / `demos.json`).
//!
//! This crate depends strictly on public, cross-platform `nativeview-*` crates with zero
//! web-only dependencies so every demo compiles identically for native targets and `wasm32`.

#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]
#![warn(missing_docs)]

pub mod catalog;
pub mod demos;
pub mod primitives;

use nativeview_view::AnyView;

pub use catalog::{
    DEMOS, DemoCategory, DemoFrame, DemoPrimitiveRef, DemoSpec, demo_by_slug, demos_in_category,
    search_demos,
};
pub use primitives::{ClipInsetRect, ClipInversionPortal};

/// Builds the full interactive view for the demo matching `slug`.
///
/// Returns `None` when `slug` is not registered in [`DEMOS`].
#[must_use]
pub fn build_demo_live(slug: &str) -> Option<AnyView> {
    match slug {
        "flight-search" => Some(demos::flight_search::view()),
        "fluid-sheet" => Some(demos::fluid_sheet::view()),
        "shared-deck" => Some(demos::shared_deck::view()),
        "tactile-dial" => Some(demos::tactile_dial::view()),
        "shader-field" => Some(demos::shader_field::view()),
        "rolling-otp" => Some(demos::rolling_otp::view()),
        "tactile-controls" => Some(demos::tactile_controls::view()),
        "motion-catalog" => Some(demos::motion_catalog::view()),
        "like-burst" => Some(demos::like_burst::view()),
        "mobile-craft" => Some(demos::mobile_craft::view()),
        _ => None,
    }
}

/// Builds the compact gallery preview card view for the demo matching `slug`.
///
/// Returns `None` when `slug` is not registered in [`DEMOS`].
#[must_use]
pub fn build_demo_preview(slug: &str) -> Option<AnyView> {
    match slug {
        "flight-search" => Some(demos::flight_search::preview()),
        "fluid-sheet" => Some(demos::fluid_sheet::preview()),
        "shared-deck" => Some(demos::shared_deck::preview()),
        "tactile-dial" => Some(demos::tactile_dial::preview()),
        "shader-field" => Some(demos::shader_field::preview()),
        "rolling-otp" => Some(demos::rolling_otp::preview()),
        "tactile-controls" => Some(demos::tactile_controls::preview()),
        "motion-catalog" => Some(demos::motion_catalog::preview()),
        "like-burst" => Some(demos::like_burst::preview()),
        "mobile-craft" => Some(demos::mobile_craft::preview()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_tables::tables::register_core_tables;
    use nativeview_view::ReactiveSurface;

    use super::*;

    const BANNED_PROMOTIONAL_WORDS: &[&str] = &[
        "flagship",
        "seamless",
        "blazing",
        "powerful",
        "robust",
        "world-class",
        "native-speed",
        "zero-overhead",
        "high-performance",
    ];

    fn is_hex_color(s: &str) -> bool {
        let Some(hex) = s.strip_prefix('#') else {
            return false;
        };
        hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit())
    }

    #[test]
    fn catalog_entries_are_well_formed_and_unique() {
        assert_eq!(DEMOS.len(), 10);
        let mut slugs = BTreeSet::new();
        let mut routes = BTreeSet::new();

        for spec in DEMOS {
            assert!(slugs.insert(spec.slug), "duplicate slug: {}", spec.slug);
            assert!(routes.insert(spec.route), "duplicate route: {}", spec.route);
            assert_eq!(spec.route, format!("/demos/{}", spec.slug));
            assert!(!spec.title.trim().is_empty());
            assert!(!spec.tagline.trim().is_empty());
            assert!(
                is_hex_color(spec.accent_hex),
                "invalid accent hex for {}: {}",
                spec.slug,
                spec.accent_hex
            );
            assert!(!spec.primitives.is_empty(), "missing primitives for {}", spec.slug);
            for pref in spec.primitives {
                assert!(!pref.label.trim().is_empty());
                assert!(
                    pref.docs_route.starts_with("/docs/"),
                    "docs_route must start with /docs/: {}",
                    pref.docs_route
                );
            }
            assert!(!spec.source.trim().is_empty(), "empty source for {}", spec.slug);
            assert!(
                spec.source.contains("pub fn view()"),
                "source for {} must expose pub fn view()",
                spec.slug
            );
            assert!(
                spec.source.contains("pub fn preview()"),
                "source for {} must expose pub fn preview()",
                spec.slug
            );
            assert!(!spec.web_systems.is_empty(), "missing web_systems for {}", spec.slug);

            for banned in BANNED_PROMOTIONAL_WORDS {
                let contains_ci = |haystack: &str| {
                    let h = haystack.as_bytes();
                    let n = banned.as_bytes();
                    n.len() <= h.len()
                        && h.windows(n.len())
                            .any(|w| w.iter().zip(n.iter()).all(|(a, b)| a.eq_ignore_ascii_case(b)))
                };
                assert!(
                    !contains_ci(spec.title) && !contains_ci(spec.tagline),
                    "banned promotional term '{banned}' in demo {}",
                    spec.slug
                );
            }
        }
    }

    #[test]
    fn lookup_and_search_helpers_work() {
        assert_eq!(
            demo_by_slug("flight-search").map(|d| d.title),
            Some("Aligned Flight Search")
        );
        assert!(demo_by_slug("does-not-exist").is_none());

        for &cat in DemoCategory::ALL {
            assert_eq!(DemoCategory::from_slug(cat.slug()), Some(cat));
            assert!(!demos_in_category(cat).is_empty());
        }
        assert_eq!(DemoCategory::from_slug("unknown"), None);

        for &frame in DemoFrame::ALL {
            assert_eq!(DemoFrame::from_slug(frame.slug()), Some(frame));
            assert!(!frame.label().is_empty());
        }
        assert_eq!(DemoFrame::Auto.dimensions(), None);
        assert!(DemoFrame::Phone.dimensions().is_some());
        assert!(DemoFrame::Square.dimensions().is_some());
        assert!(DemoFrame::Wide.dimensions().is_some());
        assert_eq!(DemoFrame::from_slug("unknown"), None);

        assert_eq!(search_demos("").len(), DEMOS.len());
        assert_eq!(search_demos("   ").len(), DEMOS.len());
        let shader_matches = search_demos("SHADER");
        assert_eq!(shader_matches.len(), 3);
        assert_eq!(shader_matches[0].slug, "shader-field");
        assert_eq!(shader_matches[1].slug, "tactile-controls");
        assert_eq!(shader_matches[2].slug, "mobile-craft");
        assert_eq!(search_demos("BoxShape").len(), 1);
        assert_eq!(search_demos("BoxShape")[0].slug, "flight-search");
        assert!(search_demos("zzzz-no-match").is_empty());
    }

    #[test]
    fn all_demos_build_and_mount_live_and_preview() {
        register_core_tables();
        assert!(build_demo_live("missing").is_none());
        assert!(build_demo_preview("missing").is_none());

        for (idx, spec) in DEMOS.iter().enumerate() {
            let slug = spec.slug;
            let live_id = SurfaceId::from_raw_or_null((idx as u32) * 2 + 1);
            let mut live_surface = ReactiveSurface::new(live_id, move || {
                build_demo_live(slug).expect("registered demo must build live view")
            });
            live_surface.reconcile(FrameId(1));
            assert!(
                live_surface.store().live_nodes().count() > 0,
                "live view for {slug} mounted zero nodes"
            );

            let preview_id = SurfaceId::from_raw_or_null((idx as u32) * 2 + 2);
            let mut preview_surface = ReactiveSurface::new(preview_id, move || {
                build_demo_preview(slug).expect("registered demo must build preview view")
            });
            preview_surface.reconcile(FrameId(1));
            assert!(
                preview_surface.store().live_nodes().count() > 0,
                "preview view for {slug} mounted zero nodes"
            );
        }
    }
}
