//! Single-pass, zero-alloc `document.title` and `<head>` `<meta>` / canonical tag
//! synchronization across routes, modal stacks, and tabs.

use std::borrow::Cow;

use crate::route::{Routable, RouteMeta};
use crate::stack::RouteEntry;

use super::{HistoryBackend, WebHistoryAdapter};

/// Marker attribute placed on router-managed `<meta>` / `<link rel="canonical">` elements so
/// SPA route transitions cleanly remove stale route tags without touching static `<head>` tags.
pub const ROUTE_META_ATTR: &str = "data-nv-route-meta";

impl<R: Routable, H: HistoryBackend> WebHistoryAdapter<R, H> {
    /// Synchronizes both `document.title` and route-level `<meta>` / canonical tags across open
    /// modals (top to bottom) falling back to `current`.
    pub(crate) fn sync_effective_head(&mut self, modals: &[RouteEntry<R>], current: &R) {
        self.sync_effective_title(modals, current);
        self.sync_effective_meta(modals, current);
    }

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

    /// Resolves the topmost non-empty valid `document_meta()` across open modals falling back to
    /// `current`, deduplicating unchanged filtered slices so DOM `<head>` is untouched when tags match.
    pub(crate) fn sync_effective_meta(&mut self, modals: &[RouteEntry<R>], current: &R) {
        let filter = |raw: Cow<'static, [RouteMeta]>| -> Cow<'static, [RouteMeta]> {
            if raw.iter().all(RouteMeta::is_valid) {
                raw
            } else {
                Cow::Owned(raw.iter().filter(|m| m.is_valid()).cloned().collect())
            }
        };
        let resolved = modals
            .iter()
            .rev()
            .map(|m| filter(m.route.document_meta()))
            .find(|tags| !tags.is_empty())
            .unwrap_or_else(|| filter(current.document_meta()));

        // On cold load with empty metadata, skip writing so static `<head>` stays untouched.
        if self.last_meta.is_none() && resolved.is_empty() {
            return;
        }
        if self.last_meta.as_deref() == Some(resolved.as_ref()) {
            return;
        }
        self.backend.sync_meta(resolved.as_ref());
        self.last_meta = Some(resolved);
    }
}
