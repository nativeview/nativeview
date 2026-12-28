//! Effective box-generating properties resolved by [`super::StyleCascade::effective_box`].

use nativeview_store::{NodeId, NodeStore, RowPatchView};
use nativeview_tables::media::ConditionalTier;
use nativeview_tables::tables::list_marker::{is_list_marker, resolve_inherited_list_style};
use nativeview_tables::tables::{
    ContainerType, Display, Layout, LayoutRef, ListStylePosition, Position, is_closed_overlay,
};

use super::cascade_display;

/// A node's effective box-generating properties ([`super::StyleCascade::effective_box`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectiveBox {
    /// Effective CSS `display` mode.
    pub display: Display,
    /// Effective CSS `position` mode.
    pub position: Position,
    /// `Normal` whenever the node is hidden.
    pub container_type: ContainerType,
    /// Hidden regardless of `display` (hidden input, closed overlay, failing `show_on`).
    pub forced_hidden: bool,
}

impl EffectiveBox {
    pub(crate) const FORCED_HIDDEN: Self = Self {
        display: Display::None,
        position: Position::Static,
        container_type: ContainerType::Normal,
        forced_hidden: true,
    };

    #[inline]
    pub(crate) fn from_layout(
        store: &NodeStore,
        id: NodeId,
        layout: Option<LayoutRef<'_>>,
        show_on_hidden: bool,
    ) -> Self {
        if show_on_hidden || is_closed_overlay(store, id) {
            return Self::FORCED_HIDDEN;
        }
        let (mut display, mut position, container_type) = layout.map_or(
            (Display::default(), Position::Static, ContainerType::Normal),
            |l| (l.display(), l.position(), l.container_type()),
        );
        if is_list_marker(store, id) {
            let list = resolve_inherited_list_style(store, id);
            if !list.has_marker() {
                display = Display::None;
            } else if list.position == ListStylePosition::Outside {
                position = Position::Absolute;
            }
        }
        Self { display, position, container_type, forced_hidden: false }
    }

    #[inline]
    pub(crate) fn base(store: &NodeStore, id: NodeId) -> Self {
        Self::from_layout(store, id, store.try_row::<Layout>(id), false)
    }

    /// Folds one cascaded patch (`tier == None` for state rules).
    #[inline]
    pub(crate) fn apply(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        tier: Option<ConditionalTier>,
        pv: RowPatchView<'_>,
    ) {
        if let Some(d) = pv.get_prop(Layout::DISPLAY) {
            self.display = cascade_display(store, id, self.display, tier, d);
        }
        if let Some(p) = pv.get_prop(Layout::POSITION) { self.position = p; }
        if let Some(c) = pv.get_prop(Layout::CONTAINER_TYPE) { self.container_type = c; }
    }

    /// Returns `true` when `self.display == Display::None`.
    #[inline]
    pub fn is_none(self) -> bool { self.display == Display::None }

    /// Returns `true` when `self.display == Display::Contents`.
    #[inline]
    pub fn is_contents(self) -> bool { self.display == Display::Contents }

    /// `position: absolute | fixed` on a box (not `none`, not `contents`).
    #[inline]
    pub fn is_out_of_flow(self) -> bool {
        !matches!(self.display, Display::None | Display::Contents)
            && matches!(self.position, Position::Absolute | Position::Fixed)
    }
}
