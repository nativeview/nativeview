//! Zoom navigation: a pressed source node morphs into its destination across an SPA route change
//! (`nativeview-motion` shared-element projection with [`SharedContentMode::ClipMorph`]).
//!
//! Several sources may open one destination (e.g. two tiles linking to the same guide). Each source
//! owns a distinct `layout_id`; [`ZoomHandoff`] records which one was pressed for a destination
//! key, and [`ZoomNodeExt::zoom_destination`] adopts it on the next page.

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

/// Records the `layout_id` of the last pressed zoom source per destination key.
#[derive(Clone, Copy)]
pub struct ZoomHandoff {
    active: LocalSignal<Option<(String, String)>>,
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

    /// Records that the source `layout_id` is zooming into destination `dest_key`.
    pub fn record(&self, dest_key: impl Into<String>, layout_id: impl Into<String>) {
        self.active.set(Some((dest_key.into(), layout_id.into())));
    }

    /// The `layout_id` of the last source pressed for `dest_key`, if the last press targeted it.
    #[must_use]
    pub fn active_layout_id(&self, dest_key: &str) -> Option<String> {
        self.active.with_untracked(|slot| {
            slot.as_ref()
                .filter(|(key, _)| key == dest_key)
                .map(|(_, layout_id)| layout_id.clone())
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

impl DocsLinkExt for Node {
    fn docs_link(self, route: DocsRoute, label: &str) -> Self {
        let Some(state) = try_use_docs_state() else {
            return self;
        };
        link_parts(self, state, &route, label).on_press(move |_| navigate_to(state, route.clone()))
    }
}

/// Zoom navigation on any [`Node`].
pub trait ZoomNodeExt: Sized {
    /// Makes the node a zoom source: semantic `<a href>` + `role="link"` named `label`, a
    /// [`SharedContentMode::ClipMorph`] `layout_id`, and a press that records `layout_id` for
    /// `dest_key` and navigates to `route`. Outside a docs app (static exports) the node is
    /// returned unchanged.
    #[must_use]
    fn zoom_link(self, route: DocsRoute, label: &str, dest_key: &str, layout_id: &str) -> Self;

    /// Makes the node a zoom destination: adopts the `layout_id` the last pressed source recorded
    /// for `dest_key`, else `default_layout_id` (`None` leaves the node unprojected).
    #[must_use]
    fn zoom_destination<'a>(self, dest_key: &str, default_layout_id: impl Into<Option<&'a str>>) -> Self;
}

impl ZoomNodeExt for Node {
    fn zoom_link(self, route: DocsRoute, label: &str, dest_key: &str, layout_id: &str) -> Self {
        let Some(state) = try_use_docs_state() else {
            return self;
        };
        let handoff = try_use_zoom_handoff();
        let (dest_key, source_id) = (dest_key.to_owned(), layout_id.to_owned());
        link_parts(self, state, &route, label)
            .layout_id_with(layout_id, clip_morph())
            .on_press(move |_| {
                if let Some(handoff) = handoff {
                    handoff.record(dest_key.clone(), source_id.clone());
                }
                navigate_to(state, route.clone());
            })
    }

    fn zoom_destination<'a>(self, dest_key: &str, default_layout_id: impl Into<Option<&'a str>>) -> Self {
        let recorded = try_use_zoom_handoff().and_then(|h| h.active_layout_id(dest_key));
        match recorded.as_deref().or(default_layout_id.into()) {
            Some(layout_id) => self.layout_id_with(layout_id, clip_morph()),
            None => self,
        }
    }
}
