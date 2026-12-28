//! The app's colour scheme: the light or dark appearance the app declares for its whole window,
//! which hosts apply to the system chrome they own (Android status / navigation bar icons, the iOS
//! status bar style, the browser's `theme-color`, window title bars).
//!
//! CSS gives the page's root element that role (`:root { color-scheme: dark }`). An app built from
//! components declares it one level lower, on the node of its theme provider, so the rule here is
//! the outermost declaration: the shallowest displayed node whose own `color-scheme` is `light` or
//! `dark`, the first in tree order among equally deep ones. A `display: none` subtree declares
//! nothing. `None` means the app declares no scheme, so the host follows the OS.

use nativeview_abi::ColorScheme;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_tables::tables::{ColorSchemeHint, Display, Layout, Overlay, Responsive, Visual};

use super::style_cascade::{ResponsivePatches, StyleCascade};
use super::LaidOutScene;
use crate::{MAX_TREE_DEPTH, StoreLayoutEngine};

const VISUAL_COLOR_SCHEME_MASK: u32 = 1u32 << Visual::COLOR_SCHEME.word();
const LAYOUT_DISPLAY_MASK: u32 = 1u32 << Layout::DISPLAY.word();

/// The outermost declared colour scheme under [`NodeId::ROOT`], breadth first. `own(id)` is the
/// node's own `color-scheme` (`None`: the node is not displayed, so its subtree is skipped).
/// `queue` is caller-owned scratch: zero allocations once it has grown to the widest level walked.
pub fn outermost_color_scheme(
    store: &NodeStore,
    queue: &mut Vec<NodeId>,
    mut own: impl FnMut(NodeId) -> Option<ColorSchemeHint>,
) -> Option<ColorScheme> {
    queue.clear();
    if !store.is_live(NodeId::ROOT) {
        return None;
    }
    queue.push(NodeId::ROOT);
    let mut head = 0;
    while let Some(&id) = queue.get(head) {
        head += 1;
        match own(id) {
            None => {}
            Some(ColorSchemeHint::Light) => return Some(ColorScheme::Light),
            Some(ColorSchemeHint::Dark) => return Some(ColorScheme::Dark),
            Some(ColorSchemeHint::Auto) => queue.extend(store.children(id).iter().filter(|&&c| c != id)),
        }
    }
    None
}

/// Whether a commit can change [`outermost_color_scheme`]: tree structure, a `color-scheme` or
/// `display` word, overlays (a closed one is hidden) or cascade rules (`@media`, state rules).
pub fn color_scheme_inputs_touched(changes: &ChangeSet) -> bool {
    let masked = |slot, mask: u32| {
        changes
            .table(slot)
            .is_some_and(|td| !td.detached.is_empty() || td.masks.iter().any(|&m| m & mask != 0))
    };
    !changes.created.is_empty()
        || !changes.removed.is_empty()
        || !changes.children.is_empty()
        || masked(Visual::slot(), VISUAL_COLOR_SCHEME_MASK)
        || masked(Layout::slot(), LAYOUT_DISPLAY_MASK)
        || changes.table(Overlay::slot()).is_some()
        || changes.table(Responsive::slot()).is_some()
}

impl<R: ResponsivePatches + ?Sized> StyleCascade<'_, R> {
    /// Resolved inherited dark color-scheme state of `id` (`true` = dark, `false` = light),
    /// walking ancestors through the cascade until an explicit `Light`/`Dark` hint is found,
    /// falling back to `fallback_dark` (typically `media_env.dark_mode`). Zero allocations.
    pub fn is_dark_color_scheme(&self, store: &NodeStore, id: NodeId, fallback_dark: bool) -> bool {
        let mut cur = Some(id);
        for _ in 0..MAX_TREE_DEPTH {
            let Some(node) = cur else { break };
            match self.scalar(store, node, Visual::COLOR_SCHEME) {
                ColorSchemeHint::Dark => return true,
                ColorSchemeHint::Light => return false,
                ColorSchemeHint::Auto => cur = store.parent(node).filter(|&p| p != node),
            }
        }
        fallback_dark
    }
}

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// The app's colour scheme under this scene's full style cascade (`@media`, `@container`,
    /// state rules, closed overlays): see [`outermost_color_scheme`].
    pub fn color_scheme(&self, store: &NodeStore, queue: &mut Vec<NodeId>) -> Option<ColorScheme> {
        let cascade = self.style_cascade();
        outermost_color_scheme(store, queue, |id| {
            (cascade.display(store, id) != Display::None).then(|| cascade.scalar(store, id, Visual::COLOR_SCHEME))
        })
    }

    /// Resolved inherited dark color-scheme state of `id` through this scene's style cascade,
    /// falling back to `self.media_env().dark_mode`. Zero allocations.
    #[inline]
    pub fn is_dark_color_scheme(&self, store: &NodeStore, id: NodeId) -> bool {
        self.style_cascade()
            .is_dark_color_scheme(store, id, self.media_env().dark_mode)
    }
}
