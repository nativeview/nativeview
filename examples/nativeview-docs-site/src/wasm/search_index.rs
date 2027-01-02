//! The binary indices of the site (`search.nv-idx`, `api-manifest.nv-api`, and the
//! `api/<lang>/<crate>.nv-api` shards), which the session loads when something needs them.

use nativeview_docs::{DocsLanguage, SearchIndexSource};
use nativeview_mdx::{API_MANIFEST_FILE_NAME, SEARCH_INDEX_FILE_NAME, api_crate_shard_path};
use wasm_bindgen::prelude::JsValue;

use super::DocsWebSession;
use super::fetch::SiteFile;
use super::pump::schedule_session_repaint;

/// Loads the indices that the open search and the active route need.
pub(super) fn sync_indices(session: &DocsWebSession, language: DocsLanguage) {
    let docs = session.host.state_handle();
    let (search_open, search_missing) = docs
        .read_with(|s| {
            let is_missing = s.search_index_source() != SearchIndexSource::BinaryFetched;
            (s.search_open, is_missing && s.search_load().is_wanted())
        })
        .unwrap_or_default();
    if search_open && search_missing {
        session.fetches.forget(SEARCH_INDEX_FILE_NAME);
        if docs.write_with(|s| s.begin_search_index_load()).unwrap_or(false) {
            schedule_session_repaint(session.self_weak.clone());
        }
        session.load(SiteFile {
            path: SEARCH_INDEX_FILE_NAME.to_owned(),
            install: |host, bytes| host.install_search_index_bytes(bytes).map(drop).map_err(|e| e.to_string()),
            on_failure: Some(|host, _, error| {
                host.state_handle().write_with(|s| s.fail_search_index(error));
            }),
        });
    }

    let Some(api) = session.host.api_index() else {
        if search_open || route_needs_api_index(&session.last_route) {
            session.load(SiteFile {
                path: API_MANIFEST_FILE_NAME.to_owned(),
                install: |host, bytes| host.install_api_index_bytes(bytes).map(drop).map_err(|e| e.to_string()),
                on_failure: None,
            });
        }
        return;
    };
    if let Some(crate_name) = api_crate_for_route(&session.last_route)
        && api.crate_by_name(crate_name).is_some_and(|(idx, _)| api.crate_has_language(idx, language))
    {
        session.load(SiteFile {
            path: api_crate_shard_path(crate_name, language),
            install: |host, bytes| host.merge_api_shard_bytes(bytes).map(drop).map_err(|e| e.to_string()),
            on_failure: None,
        });
    }
}

pub(super) fn consume_initial_search_query_param(window: &web_sys::Window) -> bool {
    let Ok(search) = window.location().search() else {
        return false;
    };
    let mut found = false;
    let mut remaining = Vec::new();
    for pair in search.trim_start_matches('?').split('&').filter(|p| !p.is_empty()) {
        if pair == "search=1" || pair == "search=true" {
            found = true;
        } else {
            remaining.push(pair);
        }
    }
    if !found {
        return false;
    }
    if let (Ok(pathname), Ok(hash), Ok(history)) = (
        window.location().pathname(),
        window.location().hash(),
        window.history(),
    ) {
        let mut clean = pathname;
        if !remaining.is_empty() {
            clean.push('?');
            clean.push_str(&remaining.join("&"));
        }
        clean.push_str(&hash);
        // The entry keeps its identity.
        let state = history.state().unwrap_or(JsValue::NULL);
        let _ = history.replace_state_with_url(&state, "", Some(&clean));
    }
    true
}

/// Returns `true` for `/docs` and `/docs/**` routes that render API reference pages or inline
/// API symbol links from `api-manifest.nv-api`.
fn route_needs_api_index(route: &str) -> bool {
    let trimmed = route.trim().trim_end_matches('/');
    let prefix = crate::site::DOCS_ROUTE_PREFIX.trim_end_matches('/');
    trimmed == prefix
        || trimmed
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Extracts `<crate>` from `/docs/api/<crate>` or locale-prefixed `/docs/<locale>/api/<crate>`
/// routes using the shared strict [`nativeview_docs::api_crate_for_public_route`] helper against
/// a lazily cached immutable site config (zero rebuild/allocations per lookup).
fn api_crate_for_route(route: &str) -> Option<&str> {
    static ROUTE_CONFIG: std::sync::OnceLock<nativeview_docs::DocsSiteConfig> =
        std::sync::OnceLock::new();
    let cfg = ROUTE_CONFIG.get_or_init(|| crate::site::nv_docs_site_config(""));
    nativeview_docs::api_crate_for_public_route(cfg, route)
}
