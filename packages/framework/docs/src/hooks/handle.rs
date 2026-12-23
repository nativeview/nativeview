//! Thread-safe host handle [`DocsStateHandle`] bound to a mounted [`crate::DocsState`].

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_mdx::{
    ApiIndex, ApiIndexError, CompiledPage, PageCodecError, SearchIndex, SearchIndexError,
};
use nativeview_reactive::SharedSignal;

use crate::route::DocsRoute;
use crate::state::{DocsAppState, SearchIndexSource};

static NEXT_BIND_TOKEN: AtomicU64 = AtomicU64::new(1);

type BoundDocsSignal = (u64, SharedSignal<DocsAppState>);

/// Thread-safe handle bound to the mounted [`crate::DocsState`] so hosts can inject fetched binary
/// `search.nv-idx` buffers, update scroll-spy active headings, or clear timed copy indicators.
#[derive(Clone, Default)]
pub struct DocsStateHandle(Arc<Mutex<Option<BoundDocsSignal>>>);

impl fmt::Debug for DocsStateHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DocsStateHandle").finish_non_exhaustive()
    }
}

impl PartialEq for DocsStateHandle {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for DocsStateHandle {}

impl DocsStateHandle {
    /// Creates an unbound [`DocsStateHandle`] ready to pass into [`crate::DocsSiteConfig`].
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn bind(&self, state: SharedSignal<DocsAppState>) -> u64 {
        let token = NEXT_BIND_TOKEN.fetch_add(1, Ordering::Relaxed);
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some((token, state));
        token
    }

    pub(crate) fn unbind_if_same(&self, token: u64) {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|(t, _)| *t == token) {
            *slot = None;
        }
    }

    /// Reads the bound [`DocsAppState`] if a docs surface is currently mounted.
    pub fn read_with<R>(&self, f: impl FnOnce(&DocsAppState) -> R) -> Option<R> {
        let sig = self
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|(_, s)| s.clone())?;
        Some(sig.with(f))
    }

    /// Mutates the bound [`DocsAppState`] if a docs surface is currently mounted.
    pub fn write_with<R>(&self, f: impl FnOnce(&mut DocsAppState) -> R) -> Option<R> {
        let sig = self
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|(_, s)| s.clone())?;
        Some(sig.with_mut(f))
    }

    /// Decodes a fetched binary `search.nv-idx` buffer and installs it into the mounted docs state.
    pub fn load_search_index_bytes(&self, bytes: &[u8]) -> Option<Result<usize, SearchIndexError>> {
        self.write_with(|s| s.load_search_index_bytes(bytes))
    }

    /// Replaces the mounted docs surface's search index with `index`, returning `true` if bound.
    pub fn replace_search_index(
        &self,
        index: Arc<SearchIndex>,
        source: SearchIndexSource,
    ) -> bool {
        self.write_with(|s| s.replace_search_index(index, source))
            .is_some()
    }

    /// Decodes a fetched binary `api.nv-api` buffer and installs it into the mounted docs state.
    pub fn load_api_index_bytes(&self, bytes: &[u8]) -> Option<Result<usize, ApiIndexError>> {
        self.write_with(|s| s.load_api_index_bytes(bytes))
    }

    /// Replaces the mounted docs surface's API reference index, returning `true` if bound.
    pub fn replace_api_index(&self, index: Arc<ApiIndex>) -> bool {
        self.write_with(|s| s.replace_api_index(index)).is_some()
    }

    /// Installs a pre-compiled remote [`CompiledPage`] into the mounted docs site.
    pub fn install_remote_page(&self, page: CompiledPage) -> bool {
        self.write_with(|s| s.install_remote_page(page))
            .unwrap_or(false)
    }

    /// Decodes a fetched binary `*.nv-page` buffer and installs it into the mounted docs site.
    pub fn install_remote_page_bytes(&self, bytes: &[u8]) -> Option<Result<bool, PageCodecError>> {
        self.write_with(|s| s.install_remote_page_bytes(bytes))
    }

    /// Returns the static asset path (`pages/<slug>.<h>.nv-page`) for `route`, if remote-backed.
    pub fn remote_page_asset_path(&self, route: &str) -> Option<String> {
        self.read_with(|s| s.remote_page_asset_path(route).map(str::to_owned))
            .flatten()
    }

    /// Updates the scroll-spy active ToC heading anchor, returning `true` if it changed.
    pub fn set_scroll_spy_anchor(&self, anchor: Option<String>) -> bool {
        let changed = self
            .read_with(|s| s.active_anchor != anchor)
            .unwrap_or(false);
        if !changed {
            return false;
        }
        self.write_with(|s| s.set_scroll_spy_anchor(anchor))
            .unwrap_or(false)
    }

    /// Updates the mounted docs viewport dimensions on host resize so reactive viewport-clamped
    /// surfaces (like the workbench popover) re-layout.
    pub fn set_viewport(&self, width: f32, height: f32) -> bool {
        self.write_with(|s| {
            let before = s.viewport_rev;
            s.set_viewport(width, height);
            s.viewport_rev != before
        })
        .unwrap_or(false)
    }

    /// Installs host-measured scroll-spy viewport height and heading Y offsets.
    pub fn set_scroll_spy_layout(
        &self,
        viewport_height: f32,
        headings: Vec<(String, f32)>,
    ) -> bool {
        self.write_with(|s| s.set_scroll_spy_layout(viewport_height, headings))
            .unwrap_or(false)
    }

    /// Returns the active route of the mounted docs surface, if bound.
    pub fn active_route(&self) -> Option<DocsRoute> {
        self.read_with(|s| s.active_route.clone())
    }

    /// Navigates the mounted docs surface to `route` in place (without rebuilding the surface),
    /// returning `true` when the route changed.
    pub fn navigate(&self, route: DocsRoute) -> bool {
        let changed = self
            .read_with(|s| s.active_route != route)
            .unwrap_or(false);
        if !changed {
            return false;
        }
        self.write_with(|s| s.navigate(route)).is_some()
    }

    /// Navigates the mounted page to `#anchor` on the current route.
    pub fn navigate_to_anchor(&self, anchor: String) -> bool {
        self.write_with(|s| s.navigate_with_anchor(None, Some(anchor)))
            .is_some()
    }

    /// Clears the `"Copied"` code-block indicator if `copied_code_seq` still matches `seq`.
    pub fn clear_copied_code_if_seq(&self, seq: u64) -> bool {
        let should_clear = self
            .read_with(|s| s.copied_code_seq == seq && s.copied_code_key.is_some())
            .unwrap_or(false);
        if !should_clear {
            return false;
        }
        self.write_with(|s| s.clear_copied_code_if_seq(seq))
            .unwrap_or(false)
    }
}
