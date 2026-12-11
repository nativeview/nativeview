//! [`PageModule`]: the capability module a docs page belongs to (every page under
//! `/modules/<slug>`), naming its crate, its API reference route, and its zoom destination.

/// Content-route prefix of module pages.
const MODULES_ROUTE: &str = "/modules/";

/// The module a page under `/modules/<slug>` documents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageModule {
    /// Module slug (`camera`), the directory under `packages/modules/`.
    pub slug: String,
}

impl PageModule {
    /// Cargo package of the module (`nativeview-camera`).
    #[must_use]
    pub fn crate_name(&self) -> String {
        format!("nativeview-{}", self.slug)
    }

    /// Content route of the crate's API reference (`/api/nativeview-camera`).
    #[must_use]
    pub fn api_route(&self) -> String {
        format!("/api/{}", self.crate_name())
    }

    /// Zoom destination key of the module's pages (see [`module_zoom_key`]).
    #[must_use]
    pub fn zoom_key(&self) -> String {
        module_zoom_key(&self.slug)
    }
}

/// The module whose pages contain `content_route` (`/modules/camera/frame-processors` →
/// `camera`); `None` for `/modules` itself and every other page.
#[must_use]
pub fn page_module(content_route: &str) -> Option<PageModule> {
    let slug = content_route.strip_prefix(MODULES_ROUTE)?.split('/').next()?;
    (!slug.is_empty()).then(|| PageModule { slug: slug.to_owned() })
}

/// [`crate::ZoomHandoff`] destination key of module `slug`'s pages: zoom sources opening the
/// module (directory cards, featured tiles) pass it as `dest_key`, and the page's title, crate
/// pill, and stage are its parts.
#[must_use]
pub fn module_zoom_key(slug: &str) -> String {
    format!("module-{slug}")
}

/// Part names shared by module zoom sources and module pages.
pub mod part {
    /// The module's name → the page `<h1>`.
    pub const TITLE: &str = "title";
    /// The crate name chip → the header crate pill.
    pub const CRATE: &str = "crate";
    /// The visual preview → the page's live stage frame.
    pub const STAGE: &str = "stage";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_module_of_every_module_page() {
        let m = page_module("/modules/camera/frame-processors").expect("module page");
        assert_eq!(m.slug, "camera");
        assert_eq!(m.crate_name(), "nativeview-camera");
        assert_eq!(m.api_route(), "/api/nativeview-camera");
        assert_eq!(page_module("/modules/media-picker").map(|m| m.crate_name()).as_deref(), Some("nativeview-media-picker"));
        assert_eq!(page_module("/modules"), None);
        assert_eq!(page_module("/modules/"), None);
        assert_eq!(page_module("/guides/camera"), None);
    }
}
