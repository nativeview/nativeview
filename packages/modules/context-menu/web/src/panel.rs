//! What each child of a rendered menu panel does, resolved from the Rust model the panel was
//! rendered from: live click and hover handlers identify a child by its position and never read
//! ids or states back from the buttons ([INV:web-no-dom-readback]).

use crate::menu::{CachedMenuSpec, FlatMenuRow, MenuNavState};

/// The effect of activating one child of a rendered menu panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelHit {
    /// The leading `Back` button of a drilled-in submenu panel.
    Back,
    /// A submenu trigger row.
    Submenu(u32),
    /// A disabled action row.
    DisabledAction,
    /// A child that does nothing: title, section header, separator, loading placeholder.
    Inert,
    /// An enabled action row.
    Action {
        /// Action ID.
        id: u32,
        /// Whether the menu stays open after activation.
        keep_open: bool,
    },
}

impl MenuNavState {
    /// One entry per top-level child of the panel rendered for `self`: `with_header` selects
    /// `render_menu_html` (a leading `Back` button or title when present) over
    /// `render_cascade_panel_html` (rows only).
    #[must_use]
    pub fn panel_hits(&self, spec: &CachedMenuSpec, with_header: bool) -> Vec<PanelHit> {
        let rows = self.active_rows(spec);
        let mut out = Vec::with_capacity(rows.len() + 1);
        if with_header && !self.submenu_path.is_empty() {
            out.push(PanelHit::Back);
        } else if with_header && !spec.title.is_empty() {
            out.push(PanelHit::Inert);
        }
        out.extend(rows.iter().map(|row| match *row {
            FlatMenuRow::Action { attributes, .. } if attributes.is_disabled() => PanelHit::DisabledAction,
            FlatMenuRow::Action { id, attributes, .. } => {
                PanelHit::Action { id, keep_open: attributes.keeps_menu_presented() }
            }
            FlatMenuRow::SubmenuTrigger { id, .. } => PanelHit::Submenu(id),
            FlatMenuRow::Header(_) | FlatMenuRow::Separator | FlatMenuRow::Deferred { .. } => PanelHit::Inert,
        }));
        out
    }
}
