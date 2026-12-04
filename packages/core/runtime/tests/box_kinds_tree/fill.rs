//! A `columns x leaves` tree for `box_kinds` relayout benches and allocation guards: every leaf
//! optionally carries a `show_on` gate, so a viewport toggle between [`NARROW`] and [`WIDE`]
//! either keeps every responsive result ([`Gate::Stable`]) or flips every leaf's kind
//! ([`Gate::Flip`]). Store-only, so the runtime's own unit tests include it too.

use nativeview_engine::Viewport;
use nativeview_store::{Length, NodeId, Transaction};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{FlexDirection, Layout, Responsive};

pub const NARROW: f32 = 800.0;
pub const WIDE: f32 = 820.0;

/// Which `show_on` gate every leaf carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    /// No `Responsive` rows.
    None,
    /// `max-width: 4000`: passes at both widths (no breakpoint crossed).
    Stable,
    /// `max-width: 809`: shown at [`NARROW`], hidden at [`WIDE`].
    Flip,
}

pub fn viewport(width: f32) -> Viewport {
    Viewport { width, height: 600.0, scale_factor: 1.0 }
}

/// Builds `columns` flex columns of `leaves` 4px leaves under the root; returns the first leaf.
pub fn fill(tx: &mut Transaction<'_>, columns: usize, leaves: usize, gate: Gate) -> NodeId {
    let gate = match gate {
        Gate::None => None,
        Gate::Stable => Some(Responsive::pack_media_query(MediaQuery::max_width(4000))),
        Gate::Flip => Some(Responsive::pack_media_query(MediaQuery::max_width(809))),
    };
    tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Row);
    let mut first_leaf = NodeId::ROOT;
    let mut cols = Vec::with_capacity(columns);
    let mut kids = Vec::with_capacity(leaves);
    for _ in 0..columns {
        let col = tx.create();
        tx.edit::<Layout>(col).flex_direction(FlexDirection::Column).flex_grow(1.0);
        kids.clear();
        for _ in 0..leaves {
            let leaf = tx.create();
            tx.edit::<Layout>(leaf).height(Length::points(4.0));
            if let Some((widths, env)) = gate {
                tx.edit::<Responsive>(leaf).show_on_widths(widths).show_on_env(env);
            }
            if first_leaf == NodeId::ROOT {
                first_leaf = leaf;
            }
            kids.push(leaf);
        }
        tx.set_children(col, &kids);
        cols.push(col);
    }
    tx.set_children(NodeId::ROOT, &cols);
    first_leaf
}
