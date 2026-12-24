//! Zoom navigation: the semantic parts of a pressed source (its title, its label chip, its
//! visual) each fly into the matching part of the destination page across an SPA route change
//! (`nativeview-motion` shared-element projection with [`SharedContentMode::ClipMorph`]).
//!
//! A source is a link ([`ZoomNodeExt::zoom_link`]) whose children mark their parts
//! ([`ZoomNodeExt::zoom_part`]); the destination marks the same part names
//! ([`ZoomNodeExt::zoom_destination`]). Several sources may open one destination (a featured
//! tile and a directory row both open a module page), so each source has its own id:
//! [`ZoomHandoff`] records which one was pressed, and the destination parts adopt that source's
//! layout ids. Parts without a counterpart simply leave or enter.

use nativeview_motion::{NodeMotionExt, SharedContentMode, SharedElementConfig};
use nativeview_reactive::{try_use_context, LocalSignal};
use nativeview_tables::tables::AriaRole;
use nativeview_ui::link_href_modifier;
use nativeview_view::{AriaProps, Node};

use crate::hooks::try_use_docs_state;
use crate::render::focusable_mod;
use crate::route::DocsRoute;
use crate::state::{navigate_to, DocsState};

/// [`nativeview_motion::projection::LayoutGroup`] namespace provided at the [`crate::DocsApp`]
/// router root so zoom sources and destinations on different routes share one projection group.
pub const ZOOM_LAYOUT_GROUP: &str = "docs-zoom";

/// The `layout_id` of `part` of zoom source `source_id`.
#[must_use]
pub fn zoom_part_id(source_id: &str, part: &str) -> String {
    format!("{source_id}/{part}")
}

#[derive(Clone)]
struct Recorded {
    dest_key: String,
    source_id: String,
    route: DocsRoute,
}

/// Records the last pressed zoom source per destination key, for the navigation it started.
#[derive(Clone, Copy)]
pub struct ZoomHandoff {
    active: LocalSignal<Option<Recorded>>,
}

impl Default for ZoomHandoff {
    fn default() -> Self {
        Self::new()
    }
}

impl ZoomHandoff {
    /// Creates an empty handoff in the current reactive scope.
    #[must_use]
    pub fn new() -> Self {
        Self { active: LocalSignal::new(None) }
    }

    /// Records that source `source_id` is zooming into destination `dest_key` at `route`.
    pub fn record(&self, dest_key: impl Into<String>, source_id: impl Into<String>, route: DocsRoute) {
        self.active.set(Some(Recorded { dest_key: dest_key.into(), source_id: source_id.into(), route }));
    }

    /// Forgets a press whose navigation is over: call on every route change with the new route.
    /// A later visit to the same page by other means (sidebar, history) then does not fly.
    pub fn retain_for(&self, route: &DocsRoute) {
        if self.active.with_untracked(|r| r.as_ref().is_some_and(|r| &r.route != route)) {
            self.active.set(None);
        }
    }

    /// The source last pressed for `dest_key`, if the last press targeted it.
    #[must_use]
    pub fn active_source(&self, dest_key: &str) -> Option<String> {
        self.active.with_untracked(|slot| {
            slot.as_ref().filter(|r| r.dest_key == dest_key).map(|r| r.source_id.clone())
        })
    }
}

/// The [`ZoomHandoff`] provided by [`crate::DocsApp`], if mounted inside one.
#[must_use]
pub fn try_use_zoom_handoff() -> Option<ZoomHandoff> {
    try_use_context::<ZoomHandoff>()
}

fn clip_morph() -> SharedElementConfig {
    SharedElementConfig::new().content(SharedContentMode::ClipMorph)
}

/// Semantic link parts shared by [`DocsLinkExt::docs_link`] and [`ZoomNodeExt::zoom_link`]:
/// `<a href>` + `role="link"` named `label`, focusable on every host.
fn link_parts(node: Node, state: DocsState, route: &DocsRoute, label: &str) -> Node {
    let href = state.with_untracked(|s| s.config.resolve_href(route.as_str()));
    node.aria(AriaProps::new().role(AriaRole::Link).label(label.to_owned()))
        .with(focusable_mod())
        .with(link_href_modifier(href))
}

/// In-app navigation on any [`Node`].
pub trait DocsLinkExt: Sized {
    /// Makes the node a link to `route` named `label`: semantic `<a href>` + `role="link"`, and a
    /// press that navigates the docs app. Outside a docs app the node is returned unchanged.
    #[must_use]
    fn docs_link(self, route: DocsRoute, label: &str) -> Self;
}

#[nativeview_view::origins(callers)]
impl DocsLinkExt for Node {
    fn docs_link(self, route: DocsRoute, label: &str) -> Self {
        let Some(state) = try_use_docs_state() else {
            return self;
        };
        link_parts(self, state, &route, label).on_press(move |_| navigate_to(state, route.clone()))
    }
}

/// Zoom navigation on any [`Node`]. Outside a docs app (static exports) every method returns the
/// node unchanged.
pub trait ZoomNodeExt: Sized {
    /// Makes the node a zoom source link: semantic `<a href>` + `role="link"` named `label`, and
    /// a press that records `source_id` for `dest_key` and navigates to `route`. Its parts are
    /// marked with [`Self::zoom_part`].
    #[must_use]
    fn zoom_link(self, route: DocsRoute, label: &str, dest_key: &str, source_id: &str) -> Self;

    /// Marks the node as `part` of zoom source `source_id` (layout id [`zoom_part_id`]).
    #[must_use]
    fn zoom_part(self, source_id: &str, part: &str) -> Self;

    /// Marks the node as `part` of zoom destination `dest_key`: it adopts the matching part of
    /// the source last pressed for `dest_key`, and is unprojected otherwise.
    #[must_use]
    fn zoom_destination(self, dest_key: &str, part: &str) -> Self;
}

#[nativeview_view::origins(callers)]
impl ZoomNodeExt for Node {
    fn zoom_link(self, route: DocsRoute, label: &str, dest_key: &str, source_id: &str) -> Self {
        let Some(state) = try_use_docs_state() else {
            return self;
        };
        let handoff = try_use_zoom_handoff();
        let (dest_key, source_id) = (dest_key.to_owned(), source_id.to_owned());
        link_parts(self, state, &route, label).on_press(move |_| {
            if let Some(handoff) = handoff {
                handoff.record(dest_key.clone(), source_id.clone(), route.clone());
            }
            navigate_to(state, route.clone());
        })
    }

    fn zoom_part(self, source_id: &str, part: &str) -> Self {
        if try_use_docs_state().is_none() {
            return self;
        }
        self.layout_id_with(&zoom_part_id(source_id, part), clip_morph())
    }

    fn zoom_destination(self, dest_key: &str, part: &str) -> Self {
        match try_use_zoom_handoff().and_then(|h| h.active_source(dest_key)) {
            Some(source_id) => self.layout_id_with(&zoom_part_id(&source_id, part), clip_morph()),
            None => self,
        }
    }
}
