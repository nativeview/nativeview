//! Call-site-hooked apply functions for `LayoutExt` / CSS Grid and staged
//! `state_rules` / `@media` / `@container` rules.
//!
//! Because these hooks are only referenced from [`TypedStyle::ext_mut`] and the rule builders
//! (`on_state`, `at`, `at_container`, `at_named_container`), LTO dead-strips them completely
//! (including `PendingStylePatch::lower_into`, `GridTracks`, and rule resource interning) in
//! bundles that never call those builders.

use std::sync::Arc;

use nativeview_store::{NodeId, Transaction};
use nativeview_tables::tables::{
    GridItem, GridLayout, GridTracks, Layout, Responsive, StyleRule, StyleRules,
};

use crate::mask::{
    E_GRID_AUTO_COLS, E_GRID_AUTO_FLOW, E_GRID_AUTO_ROWS, E_GRID_COLS, E_GRID_ITEM_ANY,
    E_GRID_LAYOUT_ANY, E_GRID_ROWS,
};
use crate::mask::overrides::{StyleOverrideMask, OVERRIDE_STYLE_RULES};
use crate::payload::{scalars, TxTableSink};
use crate::pending_patch::{commit_staged_rules, staged_rules_unchanged};
use crate::TypedStyle;

pub(crate) const EXT_PHASE_LAYOUT: u8 = 1;
pub(crate) const EXT_PHASE_GRID: u8 = 2;

pub(crate) type ApplyLayoutExtFn = fn(
    &TypedStyle,
    Option<&TypedStyle>,
    Option<&StyleOverrideMask>,
    &mut Transaction<'_>,
    NodeId,
    Option<&StyleOverrideMask>,
    u8,
);

pub(crate) type ApplyRulesFn = fn(
    &TypedStyle,
    Option<&TypedStyle>,
    Option<&StyleOverrideMask>,
    &mut Transaction<'_>,
    NodeId,
    Option<&StyleOverrideMask>,
);

/// Hook registered lazily by [`TypedStyle::ext_mut`] so apps that never use extended layout /
/// CSS Grid dead-strip `LayoutExt`, `GridLayout`, `GridItem`, and `GridTracks` interning.
#[inline(never)]
pub(crate) fn apply_layout_ext_hook(
    style: &TypedStyle,
    prev: Option<&TypedStyle>,
    prev_overrides: Option<&StyleOverrideMask>,
    tx: &mut Transaction<'_>,
    node: NodeId,
    overrides: Option<&StyleOverrideMask>,
    phase: u8,
) {
    let Some(ext) = style.extra.as_deref().and_then(|e| e.layout_ext.as_ref()) else {
        return;
    };
    let ov_em = overrides.map_or(0, |o| o.layout_ext.bits());

    if phase == EXT_PHASE_LAYOUT {
        if scalars::effective_layout_ext_mask(style, overrides) != 0 {
            let mut sink = TxTableSink::<Layout>::new(tx.edit_row_writer::<Layout>(node));
            scalars::lower_layout_ext_scalars(style, overrides, &mut sink);
        }
        return;
    }

    let em = style.layout_ext_mask.bits() & !ov_em;
    let prev_ov_em = prev_overrides.map_or(0, |o| o.layout_ext.bits());
    if (em & E_GRID_LAYOUT_ANY) != 0
        && let Some(ref g) = ext.grid
    {
        let same_ext_arc = prev
            .and_then(|p| p.extra.as_deref())
            .and_then(|e| e.layout_ext.as_ref())
            .is_some_and(|pe| Arc::ptr_eq(pe, ext));
        let prev_grid = if same_ext_arc {
            Some(g.as_ref())
        } else {
            prev.and_then(|p| p.layout_ext())
                .and_then(|e| e.grid.as_deref())
        };
        let prev_applied_em = prev.map_or(0, |p| p.layout_ext_mask.bits()) & !prev_ov_em;
        let write_cols = (em & E_GRID_COLS) != 0
            && !((prev_applied_em & E_GRID_COLS) != 0
                && (same_ext_arc
                    || prev_grid.is_some_and(|pg| {
                        pg.template_columns == g.template_columns
                            && pg.template_columns_subgrid == g.template_columns_subgrid
                    })));
        let write_rows = (em & E_GRID_ROWS) != 0
            && !((prev_applied_em & E_GRID_ROWS) != 0
                && (same_ext_arc
                    || prev_grid.is_some_and(|pg| {
                        pg.template_rows == g.template_rows
                            && pg.template_rows_subgrid == g.template_rows_subgrid
                    })));
        let write_auto_cols = (em & E_GRID_AUTO_COLS) != 0
            && !((prev_applied_em & E_GRID_AUTO_COLS) != 0
                && (same_ext_arc || prev_grid.is_some_and(|pg| pg.auto_columns == g.auto_columns)));
        let write_auto_rows = (em & E_GRID_AUTO_ROWS) != 0
            && !((prev_applied_em & E_GRID_AUTO_ROWS) != 0
                && (same_ext_arc || prev_grid.is_some_and(|pg| pg.auto_rows == g.auto_rows)));
        let write_auto_flow = (em & E_GRID_AUTO_FLOW) != 0
            && !((prev_applied_em & E_GRID_AUTO_FLOW) != 0
                && (same_ext_arc || prev_grid.is_some_and(|pg| pg.auto_flow == g.auto_flow)));
        if write_cols || write_rows || write_auto_cols || write_auto_rows || write_auto_flow {
            let mut gl = tx.edit::<GridLayout>(node);
            if write_cols {
                let cols = if g.template_columns_subgrid {
                    Some(GridTracks::subgrid())
                } else {
                    (!g.template_columns.is_empty())
                        .then(|| GridTracks::new(g.template_columns.clone()))
                };
                gl = gl.template_columns(cols.as_ref());
            }
            if write_rows {
                let rows = if g.template_rows_subgrid {
                    Some(GridTracks::subgrid())
                } else {
                    (!g.template_rows.is_empty()).then(|| GridTracks::new(g.template_rows.clone()))
                };
                gl = gl.template_rows(rows.as_ref());
            }
            if write_auto_cols {
                let acols =
                    (!g.auto_columns.is_empty()).then(|| GridTracks::from_single(&g.auto_columns));
                gl = gl.auto_columns(acols.as_ref());
            }
            if write_auto_rows {
                let arows =
                    (!g.auto_rows.is_empty()).then(|| GridTracks::from_single(&g.auto_rows));
                gl = gl.auto_rows(arows.as_ref());
            }
            if write_auto_flow {
                gl = gl.auto_flow(g.auto_flow);
            }
            let _ = gl;
        }
    }
    if (em & E_GRID_ITEM_ANY) != 0 {
        let mut sink = TxTableSink::<GridItem>::new(tx.edit_row_writer::<GridItem>(node));
        scalars::lower_grid_item_scalars(style, overrides, &mut sink);
    }
}

/// Hook registered lazily when conditional `style_rules` are added to a [`TypedStyle`] so apps
/// without staged rules dead-strip `PendingStylePatch::lower_into` and rule resource interning.
#[inline(never)]
pub(crate) fn apply_staged_rules(
    style: &TypedStyle,
    prev: Option<&TypedStyle>,
    prev_overrides: Option<&StyleOverrideMask>,
    tx: &mut Transaction<'_>,
    node: NodeId,
    overrides: Option<&StyleOverrideMask>,
) {
    let Some(ref extra) = style.extra else {
        return;
    };
    let ov_extra = overrides.map_or(0, |o| o.extra);
    let prev_ov_extra = prev_overrides.map_or(0, |o| o.extra);
    let empty_rules = None;

    if (ov_extra & OVERRIDE_STYLE_RULES == 0)
        && let Some(ref rules) = extra.style_rules
        && !rules.is_empty()
        && ((prev_ov_extra & OVERRIDE_STYLE_RULES != 0)
            || !prev.is_some_and(|p| {
                let p_rules = p.extra.as_deref().map_or(&empty_rules, |e| &e.style_rules);
                staged_rules_unchanged(p, style, p_rules, &extra.style_rules, |r| &r.patch)
            }))
    {
        commit_staged_rules(
            tx,
            style.rule_base(),
            rules.iter().map(|r| (&r.predicate, &r.patch)),
            |pred, patch| StyleRule::new(pred.clone(), patch),
            |tx, lowered| {
                tx.edit::<Responsive>(node)
                    .style_rules(Some(&StyleRules(lowered)));
            },
        );
    }
}
