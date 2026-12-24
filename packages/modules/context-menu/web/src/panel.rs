//! What each child of a rendered menu panel does, resolved from the Rust model the panel was
//! rendered from: live click and hover handlers identify a child by its position and never read
//! ids or states back from the buttons ([INV:web-no-dom-readback]).

use nativeview_context_menu::MenuElementSize;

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

/// One top-level DOM child of a rendered menu panel (either a direct item/header/separator or a
/// compact `.nv-cm-grid` group containing multiple button hits).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PanelChild {
    /// A single top-level child element.
    Single(PanelHit),
    /// A `.nv-cm-grid` container element wrapping compact `Small` or `Medium` action buttons.
    Group(Vec<PanelHit>),
}

#[inline]
fn row_to_hit(row: &FlatMenuRow<'_>) -> PanelHit {
    match *row {
        FlatMenuRow::Action { attributes, .. } if attributes.is_disabled() => PanelHit::DisabledAction,
        FlatMenuRow::Action { id, attributes, .. } => PanelHit::Action {
            id,
            keep_open: attributes.keeps_menu_presented(),
        },
        FlatMenuRow::SubmenuTrigger { id, .. } => PanelHit::Submenu(id),
        FlatMenuRow::Header(_) | FlatMenuRow::Separator | FlatMenuRow::Deferred { .. } => {
            PanelHit::Inert
        }
    }
}

impl MenuNavState {
    /// Flat per-row hit entries matching `active_rows(spec)` (with an optional leading `Back` or
    /// title entry when `with_header` is `true`).
    #[must_use]
    pub fn panel_hits(&self, spec: &CachedMenuSpec, with_header: bool) -> Vec<PanelHit> {
        let rows = self.active_rows(spec);
        let mut out = Vec::with_capacity(rows.len() + 1);
        if with_header && !self.submenu_path.is_empty() {
            out.push(PanelHit::Back);
        } else if with_header && !spec.title.is_empty() {
            out.push(PanelHit::Inert);
        }
        out.extend(rows.iter().map(row_to_hit));
        out
    }

    /// One entry per top-level DOM child of the panel rendered for `self`: matches
    /// `render_menu_html` (`with_header = true`) or `render_cascade_panel_html`
    /// (`with_header = false`), grouping contiguous `Small`/`Medium` action buttons into
    /// [`PanelChild::Group`].
    #[must_use]
    pub fn panel_child_hits(&self, spec: &CachedMenuSpec, with_header: bool) -> Vec<PanelChild> {
        let rows = self.active_rows(spec);
        let mut out = Vec::with_capacity(rows.len() + 1);
        if with_header && !self.submenu_path.is_empty() {
            out.push(PanelChild::Single(PanelHit::Back));
        } else if with_header && !spec.title.is_empty() {
            out.push(PanelChild::Single(PanelHit::Inert));
        }
        let mut idx = 0usize;
        while idx < rows.len() {
            if crate::html::is_suppressed_small_header(&rows, idx) {
                idx += 1;
                continue;
            }
            if let FlatMenuRow::Action {
                element_size: sz @ (MenuElementSize::Small | MenuElementSize::Medium),
                ..
            } = rows[idx]
            {
                let mut group = Vec::new();
                while idx < rows.len() {
                    if let FlatMenuRow::Action { element_size, .. } = rows[idx]
                        && element_size == sz
                    {
                        group.push(row_to_hit(&rows[idx]));
                        idx += 1;
                    } else {
                        break;
                    }
                }
                out.push(PanelChild::Group(group));
            } else {
                out.push(PanelChild::Single(row_to_hit(&rows[idx])));
                idx += 1;
            }
        }
        out
    }
}
