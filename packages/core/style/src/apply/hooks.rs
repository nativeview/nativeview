//! Call-site-hooked apply functions for `LayoutExt` / CSS Grid and staged
//! `state_rules` / `@media` / `@container` rules.
//!
//! Because these hooks are only referenced from [`TypedStyle::ext_mut`] and the rule builders
//! (`on_state`, `at`, `at_container`, `at_named_container`), LTO dead-strips them completely
//! (including `PendingStylePatch::lower_into`, `GridTracks`, and rule resource interning) in
//! bundles that never call those builders.

use std::sync::Arc;

use nativeview_store::{Length, NodeId, Transaction};
use nativeview_tables::container::{ContainerRule, ContainerRules};
use nativeview_tables::dim_to_length;
use nativeview_tables::interaction::StateStyleRule;
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_tables::media::ResponsiveRule;
use nativeview_tables::tables::{
    Direction, GridItem, GridLayout, GridTracks, Interaction, Layout, Responsive, ResponsiveRules,
    StateRules,
};

use crate::mask::{
    E_ASPECT_RATIO, E_COL_GAP, E_CONTAINER_TYPE, E_DIRECTION, E_DISPLAY, E_FLEX_BASIS,
    E_GRID_AUTO_COLS, E_GRID_AUTO_FLOW, E_GRID_AUTO_ROWS, E_GRID_COLS, E_GRID_COL_ITEM,
    E_GRID_ITEM_ANY, E_GRID_LAYOUT_ANY, E_GRID_ROWS, E_GRID_ROW_ITEM, E_INSET_BOTTOM, E_INSET_LEFT,
    E_INSET_RIGHT, E_INSET_TOP, E_LAYOUT_TABLE_BITS, E_MAR_INLINE_END, E_MAR_INLINE_START,
    E_PAD_INLINE_END, E_PAD_INLINE_START, E_PAD_PHYS_X, E_POSITION, E_ROW_GAP, L_GAP, L_MAR_LEFT,
    L_MAR_RIGHT, L_PAD_LEFT, L_PAD_RIGHT,
};
use crate::mask::overrides::{
    StyleOverrideMask, OVERRIDE_CONTAINER_RULES, OVERRIDE_RESPONSIVE, OVERRIDE_STATE_RULES,
};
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
    let ov_lm = overrides.map_or(0, |o| o.layout.bits());
    let ov_em = overrides.map_or(0, |o| o.layout_ext.bits());

    if phase == EXT_PHASE_LAYOUT {
        let mut em = (style.layout_ext_mask.bits() & E_LAYOUT_TABLE_BITS) & !ov_em;
        if ov_lm & L_PAD_LEFT != 0 { em &= !E_PAD_INLINE_START; }
        if ov_lm & L_PAD_RIGHT != 0 { em &= !E_PAD_INLINE_END; }
        if ov_lm & L_MAR_LEFT != 0 { em &= !E_MAR_INLINE_START; }
        if ov_lm & L_MAR_RIGHT != 0 { em &= !E_MAR_INLINE_END; }
        if ov_lm & L_GAP != 0 { em &= !(E_COL_GAP | E_ROW_GAP); }
        if em == 0 {
            return;
        }
        let mut row = tx.edit::<Layout>(node);
        if em & E_DISPLAY != 0 { row = row.display(ext.display); }
        if em & E_POSITION != 0 { row = row.position(ext.position); }
        if em & E_FLEX_BASIS != 0 { row = row.flex_basis(dim_to_length(ext.flex_basis)); }
        if em & E_INSET_TOP != 0 { row = row.inset_top(dim_to_length(ext.insets.top)); }
        if em & E_INSET_RIGHT != 0 { row = row.inset_right(dim_to_length(ext.insets.right)); }
        if em & E_INSET_BOTTOM != 0 { row = row.inset_bottom(dim_to_length(ext.insets.bottom)); }
        if em & E_INSET_LEFT != 0 { row = row.inset_left(dim_to_length(ext.insets.left)); }
        if em & E_ASPECT_RATIO != 0
            && let Some(ar) = ext.aspect_ratio
        {
            row = row.aspect_ratio(Some(ar));
        }
        if em & E_DIRECTION != 0
            && let Some(dir) = ext.direction
        {
            row = row.direction(match dir {
                LayoutDirection::Ltr => Direction::Ltr,
                LayoutDirection::Rtl => Direction::Rtl,
            });
        }
        let pad_start = (em & E_PAD_INLINE_START != 0)
            .then_some(ext.padding_inline.start)
            .flatten();
        let pad_end = (em & E_PAD_INLINE_END != 0)
            .then_some(ext.padding_inline.end)
            .flatten();
        if pad_start.is_some() || pad_end.is_some() {
            row = row.padding_inline_logical(true);
            if let Some(v) = pad_start { row = row.padding_left(Length::points(v)); }
            if let Some(v) = pad_end { row = row.padding_right(Length::points(v)); }
        }
        let mar_start = (em & E_MAR_INLINE_START != 0)
            .then_some(ext.margin_inline.start)
            .flatten();
        let mar_end = (em & E_MAR_INLINE_END != 0)
            .then_some(ext.margin_inline.end)
            .flatten();
        if mar_start.is_some() || mar_end.is_some() {
            row = row.margin_inline_logical(true);
            if let Some(v) = mar_start { row = row.margin_left(Length::points(v)); }
            if let Some(v) = mar_end { row = row.margin_right(Length::points(v)); }
        }
        if let Some(ref g) = ext.grid {
            if em & E_COL_GAP != 0
                && let Some(cg) = g.column_gap
            {
                row = row.column_gap(Length::points(cg));
            }
            if em & E_ROW_GAP != 0
                && let Some(rg) = g.row_gap
            {
                row = row.row_gap(Length::points(rg));
            }
        }
        if em & E_CONTAINER_TYPE != 0 { row = row.container_type(ext.container_type); }
        if em & E_PAD_PHYS_X != 0 {
            if ov_lm & L_PAD_LEFT == 0 { row = row.padding_phys_left(ext.padding_phys_x.0); }
            if ov_lm & L_PAD_RIGHT == 0 { row = row.padding_phys_right(ext.padding_phys_x.1); }
        }
        let _ = row;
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
        let mut gi = tx.edit::<GridItem>(node);
        if em & E_GRID_COL_ITEM != 0 {
            gi = gi
                .column_start(ext.grid_item.column.start)
                .column_end(ext.grid_item.column.end);
        }
        if em & E_GRID_ROW_ITEM != 0 {
            gi = gi
                .row_start(ext.grid_item.row.start)
                .row_end(ext.grid_item.row.end);
        }
        let _ = gi;
    }
}

/// Hook registered lazily when `state_rules`, `@media` (`responsive`), or `@container` rules are
/// added to a [`TypedStyle`] so apps without staged rules dead-strip `PendingStylePatch::lower_into`
/// and rule resource interning.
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
    let empty_state = None;
    let empty_resp = None;
    let empty_cont = None;

    if (ov_extra & OVERRIDE_STATE_RULES == 0)
        && let Some(ref rules) = extra.state_rules
        && !rules.is_empty()
        && ((prev_ov_extra & OVERRIDE_STATE_RULES != 0)
            || !prev.is_some_and(|p| {
                let p_rules = p.extra.as_deref().map_or(&empty_state, |e| &e.state_rules);
                staged_rules_unchanged(p, style, p_rules, &extra.state_rules, |r| &r.patch)
            }))
    {
        commit_staged_rules(
            tx,
            style.rule_base(),
            rules.iter().map(|r| (r.state, &r.patch)),
            StateStyleRule::new,
            |tx, lowered| {
                tx.edit::<Interaction>(node)
                    .state_rules(Some(&StateRules(lowered)));
            },
        );
    }

    if (ov_extra & OVERRIDE_RESPONSIVE == 0)
        && let Some(ref rules) = extra.responsive
        && !rules.is_empty()
        && ((prev_ov_extra & OVERRIDE_RESPONSIVE != 0)
            || !prev.is_some_and(|p| {
                let p_rules = p.extra.as_deref().map_or(&empty_resp, |e| &e.responsive);
                staged_rules_unchanged(p, style, p_rules, &extra.responsive, |r| &r.patch)
            }))
    {
        commit_staged_rules(
            tx,
            style.rule_base(),
            rules.iter().map(|r| (r.query, &r.patch)),
            ResponsiveRule::new,
            |tx, lowered| {
                tx.edit::<Responsive>(node)
                    .rules(Some(&ResponsiveRules(lowered)));
            },
        );
    }

    if (ov_extra & OVERRIDE_CONTAINER_RULES == 0)
        && let Some(ref rules) = extra.container_rules
        && !rules.is_empty()
        && ((prev_ov_extra & OVERRIDE_CONTAINER_RULES != 0)
            || !prev.is_some_and(|p| {
                let p_rules = p.extra.as_deref().map_or(&empty_cont, |e| &e.container_rules);
                staged_rules_unchanged(p, style, p_rules, &extra.container_rules, |r| &r.patch)
            }))
    {
        commit_staged_rules(
            tx,
            style.rule_base(),
            rules.iter().map(|r| ((r.query, r.name.as_ref()), &r.patch)),
            |(query, name), patch| match name {
                Some(n) => ContainerRule::named(Arc::clone(n), query, patch),
                None => ContainerRule::new(query, patch),
            },
            |tx, lowered| {
                tx.edit::<Responsive>(node)
                    .container_rules(Some(&ContainerRules(lowered)));
            },
        );
    }
}
