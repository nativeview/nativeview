//! What becomes of the parts of a site that are loaded when they are needed: pages and the search
//! index. The host loads them and reports here what happened, and the site shows it.

use super::DocsAppState;
use crate::locale::DocsUiStrings;

/// Why a part of the site could not be loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteLoadError {
    /// The server did not answer, mostly because the device is offline.
    Unreachable,
    /// The server answered with this HTTP status instead of the file.
    Status(u16),
    /// The file arrived damaged.
    Unreadable,
}

impl RemoteLoadError {
    /// Whether the site was deployed again since it was opened. The names of its files contain a hash
    /// of their content, so trying the old name again cannot help.
    #[must_use]
    pub const fn is_outdated(self) -> bool {
        matches!(self, Self::Status(404 | 410))
    }

    /// What the reader can do about it.
    #[must_use]
    pub fn explanation(self, strings: &DocsUiStrings) -> &str {
        match self {
            Self::Unreachable => &strings.load_unreachable,
            _ if self.is_outdated() => &strings.load_outdated,
            Self::Status(_) | Self::Unreadable => &strings.load_refused,
        }
    }
}

/// State of a part of the site that is loaded when it is needed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RemoteLoad {
    /// Nothing happened yet, or it is there.
    #[default]
    Idle,
    /// It is on its way for the first time.
    Loading,
    /// It did not arrive.
    Failed(RemoteLoadError),
    /// It did not arrive, and the reader or a returning network asked for it again.
    Retrying(RemoteLoadError),
}

impl RemoteLoad {
    /// Why the last attempt failed, also while the next one runs.
    #[must_use]
    pub const fn error(self) -> Option<RemoteLoadError> {
        match self {
            Self::Failed(error) | Self::Retrying(error) => Some(error),
            Self::Idle | Self::Loading => None,
        }
    }

    /// Whether the host may load it: a failure waits for somebody who asks again.
    #[must_use]
    pub const fn is_wanted(self) -> bool {
        !matches!(self, Self::Failed(_))
    }

    const fn again(self) -> Self {
        match self {
            Self::Failed(error) => Self::Retrying(error),
            other => other,
        }
    }
}

impl DocsAppState {
    /// State of the page on the active route.
    #[must_use]
    pub fn page_load(&self) -> RemoteLoad {
        self.page_load
    }

    /// Records that the page file `asset_path` could not be loaded. The failure of a page that the
    /// reader has left again changes nothing, so the page is loaded anew on the next visit.
    pub fn fail_remote_page(&mut self, asset_path: &str, error: RemoteLoadError) {
        if self.remote_page_asset_path(self.active_route.as_str()) == Some(asset_path) {
            self.page_load = RemoteLoad::Failed(error);
            self.page_rev = self.page_rev.wrapping_add(1);
        }
    }

    /// State of the search index.
    #[must_use]
    pub fn search_load(&self) -> RemoteLoad {
        self.search_load
    }

    /// Records that the search index is on its way. Returns whether that is news.
    pub fn begin_search_index_load(&mut self) -> bool {
        let is_new = self.search_load == RemoteLoad::Idle;
        if is_new {
            self.set_search_load(RemoteLoad::Loading);
        }
        is_new
    }

    /// Records that the search index could not be loaded.
    pub fn fail_search_index(&mut self, error: RemoteLoadError) {
        self.set_search_load(RemoteLoad::Failed(error));
    }

    pub(super) fn set_search_load(&mut self, load: RemoteLoad) {
        if self.search_load != load {
            self.search_load = load;
            self.entity_search_rev = self.entity_search_rev.wrapping_add(1);
        }
    }

    /// Asks the host for everything again that failed to load: the page and the search index.
    /// Returns whether there is something.
    pub fn retry_failed_loads(&mut self) -> bool {
        let page = self.page_load.again();
        let search = self.search_load.again();
        let changed = (page, search) != (self.page_load, self.search_load);
        if page != self.page_load {
            self.page_load = page;
            self.page_rev = self.page_rev.wrapping_add(1);
        }
        self.set_search_load(search);
        changed
    }
}
