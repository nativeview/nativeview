//! Single-pass, zero-alloc `document.title` synchronization across routes, modal stacks, and tabs.

use crate::route::Routable;
use crate::stack::RouteEntry;

use super::{HistoryBackend, WebHistoryAdapter};

impl<R: Routable, H: HistoryBackend> WebHistoryAdapter<R, H> {
    /// Resolves the topmost `Some(title)` across open modals (top to bottom) falling back to
    /// `current`, and updates `backend` only if the live title differs.
    pub(crate) fn sync_effective_title(&mut self, modals: &[RouteEntry<R>], current: &R) {
        let Some(title) = modals
            .iter()
            .rev()
            .map(|m| &m.route)
            .chain(std::iter::once(current))
            .find_map(Routable::document_title)
        else {
            return;
        };
        let unchanged = match self.backend.current_title() {
            Some(live) => live.as_ref() == title.as_ref(),
            None => self.last_title.as_deref() == Some(title.as_ref()),
        };
        if !unchanged {
            self.backend.set_title(&title);
        }
        self.last_title = Some(title);
    }
}
