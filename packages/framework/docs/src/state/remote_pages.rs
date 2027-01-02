//! Remote pre-compiled `*.nv-page` installation and readiness helpers for [`DocsAppState`].

use nativeview_mdx::{CompiledPage, PageCodec, PageCodecError, normalize_route};

use crate::scroll_spy::PageScroll;

use super::{DocsAppState, RemoteLoad, first_toc_heading, page_toc_for_route};

impl DocsAppState {
    /// Installs a pre-compiled remote [`CompiledPage`] into `self.site`, bumping `page_rev` and
    /// refreshing scroll-spy / active ToC anchor when the installed page matches the active route
    /// (including locale-fallback effective content routes).
    ///
    /// Returns `true` when the page transitioned from unloaded to loaded.
    pub fn install_remote_page(&mut self, page: CompiledPage) -> bool {
        let installed_route = normalize_route(&page.route);
        if !self.site.install_remote_page(page) {
            return false;
        }
        self.page_rev = self.page_rev.wrapping_add(1);
        if self
            .effective_content_route(self.active_route.as_str())
            .is_some_and(|(cr, _)| normalize_route(&cr) == installed_route)
        {
            self.page_load = RemoteLoad::Idle;
            self.active_anchor = first_toc_heading(&self.site, &self.config, &self.active_route);
            let toc = page_toc_for_route(&self.site, &self.config, &self.active_route)
                .map(|s| s.to_vec())
                .unwrap_or_default();
            self.scroll_spy.reset_for_page(&toc, PageScroll::Keep);
        }
        true
    }

    /// Decodes a checksummed `*.nv-page` buffer and installs it into `self.site`.
    pub fn install_remote_page_bytes(&mut self, bytes: &[u8]) -> Result<bool, PageCodecError> {
        let page = PageCodec::decode(bytes)?;
        Ok(self.install_remote_page(page))
    }

    /// Returns `true` when the active route's effective compiled page (including locale fallback)
    /// is ready (always `true` for custom pages, `/api` routes, and eagerly/lazily compiled sites).
    #[must_use]
    pub fn is_current_page_loaded(&self) -> bool {
        if self.custom_pages.contains(self.active_route.as_str()) {
            return true;
        }
        let Some((effective_route, _)) = self.effective_content_route(self.active_route.as_str())
        else {
            return true;
        };
        if super::is_api_content_route(&effective_route) {
            return true;
        }
        self.site.is_page_loaded(&effective_route)
    }

    /// Returns the static asset path (`pages/<slug>.<h>.nv-page`) for `route` (honoring locale
    /// fallback resolution) if it is a remote page route in `self.site`.
    #[must_use]
    pub fn remote_page_asset_path(&self, route: &str) -> Option<&str> {
        let (effective_route, _) = self.effective_content_route(route)?;
        if super::is_api_content_route(&effective_route) {
            return None;
        }
        self.site.remote_page_asset_path(&effective_route)
    }
}
