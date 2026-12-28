//! Route classification, breadcrumbs, table-of-contents headings, and titles for embedded Rust API
//! reference routes (`/api`, `/api/<crate>`, `/api/<crate>/<kind>.<Item>`).

use nativeview_mdx::{ApiIndex, ApiItemKind, ApiLanguage, ApiMemberKind, ApiRouteMatch, TocHeading};

use crate::config::DocsSiteConfig;

/// Returns `true` when `content_route` targets the embedded API reference (`/api` or `/api/...`).
#[inline]
pub fn is_api_content_route(content_route: &str) -> bool {
    let trimmed = content_route.trim().trim_end_matches('/');
    trimmed == "/api" || trimmed.starts_with("/api/")
}

/// Extracts the `<crate>` segment from a public API reference route under `config.docs_prefix`
/// (with or without a configured locale prefix, e.g. `/docs/api/<crate>/...` or
/// `/docs/de/api/<crate>/...`), returning `None` for non-API routes such as `/docs/guides/api/foo`
/// or unknown locale prefixes.
#[must_use]
pub fn api_crate_for_public_route<'a>(
    config: &DocsSiteConfig,
    public_route: &'a str,
) -> Option<&'a str> {
    let mut segs = public_route
        .trim()
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .split('/')
        .filter(|s| !s.is_empty());
    for prefix_seg in config.docs_prefix.split('/').filter(|s| !s.is_empty()) {
        if segs.next()? != prefix_seg {
            return None;
        }
    }
    let first = segs.next()?;
    let api_seg = if first == "api" {
        first
    } else if config
        .locales
        .iter()
        .any(|l| l.code.eq_ignore_ascii_case(first))
    {
        segs.next()?
    } else {
        return None;
    };
    if api_seg != "api" {
        return None;
    }
    segs.next()
}

/// Build the breadcrumb trail `(label, public_route)` for an `/api/...` route.
pub fn api_breadcrumbs(
    index: &ApiIndex,
    config: &DocsSiteConfig,
    content_route: &str,
    language: ApiLanguage,
) -> Vec<(String, String)> {
    api_breadcrumbs_in_locale(index, config, content_route, language, None)
}

/// Build the breadcrumb trail `(label, public_route)` for an `/api/...` route, preserving
/// `active_locale` prefixing when multi-locale routing is enabled.
pub fn api_breadcrumbs_in_locale(
    index: &ApiIndex,
    config: &DocsSiteConfig,
    content_route: &str,
    language: ApiLanguage,
    active_locale: Option<&str>,
) -> Vec<(String, String)> {
    let route_for = |content: &str| match active_locale {
        Some(loc) if !config.locales.is_empty() => {
            config.localized_docs_route(loc, content).as_str().to_owned()
        }
        _ => config.docs_route_for_content(content).as_str().to_owned(),
    };
    let api_root = route_for("/api");
    let mut trail = vec![("API Reference".to_owned(), api_root)];
    match index.lookup_route_in(content_route, language) {
        Some(ApiRouteMatch::Index) => trail,
        Some(ApiRouteMatch::Crate { krate, .. }) => {
            trail.push((krate.name.clone(), route_for(&krate.route())));
            trail
        }
        Some(ApiRouteMatch::Item { krate, item, .. }) => {
            trail.push((krate.name.clone(), route_for(&krate.route())));
            trail.push((item.display_name(), route_for(&item.route(&krate.name))));
            trail
        }
        None => {
            if let Some((crate_idx, item_name, _)) = index.unavailable_route_context(content_route)
            {
                let krate = &index.crates[crate_idx];
                trail.push((krate.name.clone(), route_for(&krate.route())));
                trail.push((item_name, String::new()));
            }
            trail
        }
    }
}

/// Build right-rail "On This Page" ToC headings for an `/api/...` route.
pub fn api_toc_headings(
    index: &ApiIndex,
    content_route: &str,
    language: ApiLanguage,
) -> Vec<TocHeading> {
    match index.lookup_route_in(content_route, language) {
        Some(ApiRouteMatch::Index) => index
            .crates
            .iter()
            .enumerate()
            .filter(|(idx, _)| index.crate_has_language(*idx, language))
            .map(|(_, c)| TocHeading {
                level: 2,
                id: format!("crate-{}", c.name),
                text: c.name.clone(),
                line: 0,
            })
            .collect(),
        Some(ApiRouteMatch::Crate { crate_idx, .. }) => {
            if !index.crate_has_language(crate_idx, language) {
                return Vec::new();
            }
            let mut headings = Vec::new();
            let has_primary_key_items = language == ApiLanguage::Rust
                && crate::primitives::rustdoc::crate_key_items(index, crate_idx)
                    .into_iter()
                    .any(|idx| {
                        !crate::api_view::internals::is_host_internal_item(
                            &index.items[idx].display_name(),
                        )
                    });
            if has_primary_key_items {
                headings.push(TocHeading {
                    level: 2,
                    id: "section-start".to_owned(),
                    text: "Start here".to_owned(),
                    line: 0,
                });
            }
            for kind in ApiItemKind::ALL {
                if index.items_for_crate_in(crate_idx, language).any(|it| {
                    it.kind == kind
                        && !crate::api_view::internals::is_host_internal_item(&it.display_name())
                }) {
                    headings.push(TocHeading {
                        level: 2,
                        id: format!("section-{}", kind.slug()),
                        text: kind.plural_label_in(language).to_owned(),
                        line: 0,
                    });
                }
            }
            headings
        }
        Some(ApiRouteMatch::Item { item, .. }) => {
            let mut headings = Vec::new();
            for mkind in [
                ApiMemberKind::Field,
                ApiMemberKind::Variant,
                ApiMemberKind::Method,
                ApiMemberKind::AssocType,
                ApiMemberKind::AssocConst,
            ] {
                let matching: Vec<_> = item
                    .members
                    .iter()
                    .filter(|m| {
                        m.kind == mkind
                            && !(mkind == ApiMemberKind::Method
                                && crate::api_view::internals::is_host_internal_method(
                                    &item.display_name(),
                                    &m.name,
                                ))
                    })
                    .collect();
                if matching.is_empty() {
                    continue;
                }
                headings.push(TocHeading {
                    level: 2,
                    id: format!("section-{}", mkind.anchor_prefix()),
                    text: mkind.section_title().to_owned(),
                    line: 0,
                });
                for m in matching {
                    headings.push(TocHeading {
                        level: 3,
                        id: m.anchor_id(),
                        text: m.name.clone(),
                        line: 0,
                    });
                }
            }
            headings
        }
        None => Vec::new(),
    }
}

/// Human-readable page title for `<title>` and browser document title on `/api/...` routes.
pub fn api_page_title(
    index: &ApiIndex,
    content_route: &str,
    language: ApiLanguage,
) -> Option<String> {
    if !is_api_content_route(content_route) {
        return None;
    }
    match index.lookup_route_in(content_route, language) {
        Some(ApiRouteMatch::Index) | None => Some("API Reference".to_owned()),
        Some(ApiRouteMatch::Crate { krate, .. }) => Some(format!("{} — API", krate.name)),
        Some(ApiRouteMatch::Item { krate, item, .. }) => {
            let ns = if language == ApiLanguage::Rust {
                krate.lib_name.as_str()
            } else {
                krate.name.as_str()
            };
            Some(format!("{} in {ns} — API", item.display_name()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locale::DocsLocaleConfig;

    #[test]
    fn api_crate_extractor_matches_only_exact_api_and_configured_locale_routes() {
        let cfg = DocsSiteConfig::new("Docs")
            .with_docs_prefix("/docs")
            .with_locales(
                vec![DocsLocaleConfig::english(), DocsLocaleConfig::german()],
                "en",
            );
        assert_eq!(
            api_crate_for_public_route(&cfg, "/docs/api/nativeview-camera"),
            Some("nativeview-camera")
        );
        assert_eq!(
            api_crate_for_public_route(&cfg, "/docs/de/api/nativeview-camera/struct.Camera#new"),
            Some("nativeview-camera")
        );
        assert_eq!(api_crate_for_public_route(&cfg, "/docs/api"), None);
        assert_eq!(api_crate_for_public_route(&cfg, "/docs/de/api"), None);
        assert_eq!(api_crate_for_public_route(&cfg, "/docs/guides/api/foo"), None);
        assert_eq!(api_crate_for_public_route(&cfg, "/docs/de/guides/api/foo"), None);
        assert_eq!(api_crate_for_public_route(&cfg, "/docs/zz/api/nativeview-camera"), None);
        assert_eq!(api_crate_for_public_route(&cfg, "/api/nativeview-camera"), None);

        let root_cfg = DocsSiteConfig::new("Root Docs");
        assert_eq!(
            api_crate_for_public_route(&root_cfg, "/api/nativeview-ui/struct.Button"),
            Some("nativeview-ui")
        );
        assert_eq!(api_crate_for_public_route(&root_cfg, "/guides/api/foo"), None);
    }
}
