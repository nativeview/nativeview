//! Remote `*.nv-page` site constructor and on-demand page installation for [`CompiledSite`].

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use crate::ast::{CompiledPage, CompiledSite, normalize_route};
use crate::search::SearchIndex;

use super::{NavManifest, PageCodec, PageCodecError};

#[derive(Debug, Clone)]
pub(crate) struct RemotePageSlot {
    pub(crate) asset_path: String,
    pub(crate) loaded: Arc<OnceLock<CompiledPage>>,
}

impl CompiledPage {
    /// Encodes this page into the checksummed binary `*.nv-page` wire format.
    pub fn encode(&self) -> Result<Vec<u8>, PageCodecError> {
        PageCodec::encode(self)
    }

    /// Decodes a checksummed binary `*.nv-page` buffer without panicking.
    pub fn decode(bytes: &[u8]) -> Result<Self, PageCodecError> {
        PageCodec::decode(bytes)
    }
}

impl CompiledSite {
    /// Constructs a [`CompiledSite`] backed by a binary [`NavManifest`] (`pages/manifest.nv-nav`)
    /// and an optional set of preloaded `initial_pages` (e.g. the cold-load route's `*.nv-page`),
    /// allowing additional pre-compiled pages to be installed later via [`Self::install_remote_page`]
    /// with zero runtime Markdown compilation or syntax-highlighting grammars.
    #[must_use]
    pub fn with_remote_pages(
        manifest: NavManifest,
        initial_pages: Vec<CompiledPage>,
        search_index: SearchIndex,
    ) -> Self {
        let mut pages = Vec::with_capacity(manifest.pages.len());
        let mut remote_pages = BTreeMap::new();
        for meta in &manifest.pages {
            let norm = normalize_route(&meta.route);
            remote_pages.insert(
                norm,
                RemotePageSlot {
                    asset_path: meta.asset_path.clone(),
                    loaded: Arc::new(OnceLock::new()),
                },
            );
            pages.push(meta.to_stub_page());
        }
        for page in initial_pages {
            let norm = normalize_route(&page.route);
            if let Some(slot) = remote_pages.get(&norm) {
                let _ = slot.loaded.set(page);
            } else {
                let cell = Arc::new(OnceLock::new());
                let stub = CompiledPage {
                    route: norm.clone(),
                    source_path: page.source_path.clone(),
                    frontmatter: page.frontmatter.clone(),
                    title: page.title.clone(),
                    description: page.description.clone(),
                    toc: Vec::new(),
                    blocks: Vec::new(),
                    live_blocks: Vec::new(),
                    plain_text: String::new(),
                };
                let _ = cell.set(page);
                remote_pages.insert(
                    norm,
                    RemotePageSlot {
                        asset_path: String::new(),
                        loaded: cell,
                    },
                );
                pages.push(stub);
            }
        }
        Self {
            pages,
            nav: manifest.nav,
            prev_next: manifest.prev_next,
            search_index,
            #[cfg(feature = "compile")]
            lazy_pages: BTreeMap::new(),
            remote_pages,
        }
    }

    /// Installs a decoded remote [`CompiledPage`] into its route slot.
    ///
    /// Returns `true` when the page transitioned from unloaded to loaded, or `false` if it was
    /// already installed or its route does not exist in `remote_pages`.
    pub fn install_remote_page(&self, page: CompiledPage) -> bool {
        let norm = normalize_route(&page.route);
        self.remote_pages
            .get(&norm)
            .is_some_and(|slot| slot.loaded.set(page).is_ok())
    }

    /// Returns `true` when `route`'s full compiled body is ready (either already installed for a
    /// remote-backed site, or eagerly/lazily available for an in-process site).
    #[must_use]
    pub fn is_page_loaded(&self, route: &str) -> bool {
        let norm = normalize_route(route);
        if let Some(slot) = self.remote_pages.get(&norm) {
            return slot.loaded.get().is_some();
        }
        self.has_page(&norm)
    }

    /// Returns the static asset path (e.g. `"pages/quickstart.a1b2c3d4.nv-page"`) for a remote
    /// page route, or `None` when the site is not remote-backed or the route is unknown.
    #[must_use]
    pub fn remote_page_asset_path(&self, route: &str) -> Option<&str> {
        let norm = normalize_route(route);
        self.remote_pages
            .get(&norm)
            .map(|slot| slot.asset_path.as_str())
            .filter(|path| !path.is_empty())
    }

    /// Iterates over all `(route, asset_path)` pairs registered for remote page fetching.
    pub fn remote_routes(&self) -> impl Iterator<Item = (&str, &str)> {
        self.remote_pages
            .iter()
            .filter(|(_, slot)| !slot.asset_path.is_empty())
            .map(|(route, slot)| (route.as_str(), slot.asset_path.as_str()))
    }
}
