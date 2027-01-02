//! Live semantic Accessibility tree projection and automated WCAG 2.x audit (`devtools` feature).
//!
//! Reads directly from core [`NodeStore`] tables (`Accessibility`, `Interaction`, `TextContent`,
//! `Visual`, `Typography`, `DebugId`) plus host-computed bounds and background colors, with zero module
//! dependencies, running identically on Skia, Web, Headless, and TUI hosts.

use std::collections::BTreeMap;

use crate::semantics::{SemanticStyleOracle, effective_semantic_role, hidden_by};
use nativeview_abi::{InteractionEvent, NodeId};
use nativeview_store::{MAX_TREE_DEPTH, NodeStore, NvTable, Rgba};
use nativeview_tables::tables::{
    Accessibility, AriaRole, AriaTriState, DebugId, HitOutset, Interaction, PointerEvents,
    TextContent, Typography, Visual,
};

use super::agent::DevToolsContext;
use super::diagnostics::{A11yAuditSnapshot, A11yIssueWire, A11yNodeWire, A11ySeverity};

/// Minimum WCAG 2.2 AA touch/pointer target extent in logical points (2.5.8 Target Size Minimum).
pub const MIN_TARGET_EXTENT_PT: f32 = 24.0;
const MIN_CONTRAST_NORMAL: f32 = 4.5;
const MIN_CONTRAST_LARGE: f32 = 3.0;

/// Returns `true` when `id` is an interactive control (focusable, listens for `Press`, or carries
/// an interactive semantic role) shared by both `GetA11yAudit` and `BreakRuler`. A node that says it is only
/// [`AriaRole::Presentation`] passes presses on to a control or stops them, and is none itself.
pub fn is_interactive_target(store: &NodeStore, id: NodeId) -> bool {
    if crate::is_focusable_self(store, id) {
        return true;
    }
    let role = effective_semantic_role(store, id);
    if role == Some(AriaRole::Presentation) {
        return false;
    }
    if store
        .try_row::<Interaction>(id)
        .is_some_and(|i| i.listeners().contains(InteractionEvent::Press))
    {
        return true;
    }
    role.is_some_and(AriaRole::is_control)
}

fn is_shown_node(store: &NodeStore, styles: &dyn SemanticStyleOracle, id: NodeId) -> bool {
    store.is_live(id)
        && !styles.is_display_none(store, id)
        && !crate::semantics::resolve_effective_visibility_hidden(store, styles, id)
        && styles.opacity(store, id) > 0.0
        && !store.try_row::<Accessibility>(id).is_some_and(|a| a.until_found())
}

/// WCAG 2.2 SC 2.5.8 inline exception: a link constrained by the line-height of non-target text
/// inside a block/sentence container is exempt from the minimum target box size.
pub fn is_inline_prose_link(
    store: &NodeStore,
    styles: &dyn SemanticStyleOracle,
    id: NodeId,
    role: Option<AriaRole>,
) -> bool {
    if role != Some(AriaRole::Link) {
        return false;
    }
    let Some(parent) = store.parent(id).filter(|p| !p.is_null()) else {
        return false;
    };
    let has_sibling_text = store.children(parent).iter().any(|&sib| {
        sib != id
            && is_shown_node(store, styles, sib)
            && store
                .try_row::<TextContent>(sib)
                .is_some_and(|t| !t.text().trim().is_empty())
    });
    styles.is_display_inline(store, id) && has_sibling_text
}

/// The `SMALL_TOUCH_TARGET` message for a `w x h` box grown by `outset` against `min_pt`, or
/// `None` when the effective hit area meets `min_pt`. Uses strict `< min_pt` comparison.
pub fn small_target_message_for(
    w: f32,
    h: f32,
    outset: HitOutset,
    min_pt: f32,
) -> Option<String> {
    if !min_pt.is_finite() || min_pt <= 0.0 {
        return None;
    }
    let hit_w = w + f32::from(outset.left) + f32::from(outset.right);
    let hit_h = h + f32::from(outset.top) + f32::from(outset.bottom);
    if hit_w >= min_pt && hit_h >= min_pt {
        return None;
    }
    let min = min_pt.round() as u32;
    let short = (min_pt - w.min(h)).max(0.0);
    let need = (short / 2.0).ceil() as u32;
    let size = if outset.is_zero() {
        format!("{w:.0}×{h:.0}pt")
    } else {
        format!("{w:.0}×{h:.0}pt with a {hit_w:.0}×{hit_h:.0}pt hit area")
    };
    let class = need.div_ceil(4);
    Some(format!(
        "interactive target is {size} (minimum {min}×{min}pt); grow its hit area without \
         changing layout with `.hit_outset({need}.0)` or `hit-outset-{class}`"
    ))
}

fn small_target_message(w: f32, h: f32, outset: HitOutset) -> Option<String> {
    small_target_message_for(w, h, outset, MIN_TARGET_EXTENT_PT)
}

/// Builds a semantic Accessibility tree projection and runs automated WCAG checks against `store`.
pub(crate) fn compute_a11y_audit(
    store: &NodeStore,
    ctx: &DevToolsContext<'_>,
) -> A11yAuditSnapshot {
    let mut nodes = Vec::new();
    let mut issues = Vec::new();
    let mut last_heading_level: Option<u8> = None;
    let mut seen_test_ids: BTreeMap<String, Vec<NodeId>> = BTreeMap::new();

    if store.is_live(NodeId::ROOT) {
        walk_a11y(
            store,
            ctx,
            NodeId::ROOT,
            0,
            false,
            false,
            false,
            false,
            false,
            Rgba::WHITE,
            &mut nodes,
            &mut issues,
            &mut last_heading_level,
            &mut seen_test_ids,
        );
    }

    for (tid, ids) in seen_test_ids {
        if ids.len() > 1 {
            for &nid in &ids {
                issues.push(A11yIssueWire {
                    node_id: nid,
                    severity: A11ySeverity::Warning,
                    code: "DUPLICATE_TEST_ID".to_owned(),
                    message: format!(
                        "duplicate test_id `{tid}` shared by {} live nodes",
                        ids.len()
                    ),
                });
            }
        }
    }

    let mut error_count = 0u32;
    let mut warning_count = 0u32;
    for issue in &issues {
        match issue.severity {
            A11ySeverity::Error => error_count = error_count.saturating_add(1),
            A11ySeverity::Warning => warning_count = warning_count.saturating_add(1),
        }
    }

    A11yAuditSnapshot {
        nodes,
        issues,
        error_count,
        warning_count,
    }
}

#[allow(clippy::too_many_arguments)]
fn walk_a11y(
    store: &NodeStore,
    ctx: &DevToolsContext<'_>,
    id: NodeId,
    depth: u16,
    ancestor_hidden: bool,
    ancestor_inert: bool,
    ancestor_vis_hidden: bool,
    ancestor_zero_opacity: bool,
    ancestor_pe_none: bool,
    inherited_bg: Rgba,
    nodes: &mut Vec<A11yNodeWire>,
    issues: &mut Vec<A11yIssueWire>,
    last_heading_level: &mut Option<u8>,
    seen_test_ids: &mut BTreeMap<String, Vec<NodeId>>,
) {
    if usize::from(depth) > MAX_TREE_DEPTH || !store.is_live(id) || ctx.styles.is_display_none(store, id) {
        return;
    }

    if let Some(dbg) = store.try_row::<DebugId>(id) {
        let tid = dbg.test_id();
        if !tid.is_empty() {
            seen_test_ids.entry(tid.to_owned()).or_default().push(id);
        }
    }

    let vis_hidden = ctx.styles.visibility(store, id).resolve(ancestor_vis_hidden);
    let zero_opacity = ancestor_zero_opacity || ctx.styles.opacity(store, id) <= 0.0;

    let background = (ctx.background_of)(store, id).unwrap_or_else(|| {
        Visual::BACKGROUND.get(
            store
                .words(id, Visual::slot())
                .unwrap_or(Visual::DESC.defaults),
        )
    });
    let bg = composite_over(background, inherited_bg);
    let a11y = store.try_row::<Accessibility>(id);
    let inter = store.try_row::<Interaction>(id);
    let explicit_hidden = a11y.as_ref().is_some_and(|a| a.hidden());
    let inert = ancestor_inert || inter.as_ref().is_some_and(|i| i.inert());
    let pe_none = inter
        .as_ref()
        .and_then(|i| i.pointer_events())
        .map_or(ancestor_pe_none, |pe| pe == PointerEvents::None);
    let hidden = ancestor_hidden || explicit_hidden;

    let primary_desc = store
        .get(id)
        .and_then(|node| store.table_desc(node.primary_slot()));
    let primary = primary_desc.map_or_else(
        || {
            if store.has::<TextContent>(id) {
                "nv.text"
            } else {
                "container"
            }
        },
        |desc| desc.name,
    );
    let focusable = crate::is_focusable_self(store, id);
    let disabled = inter.as_ref().is_some_and(|i| i.disabled());
    let role_opt = effective_semantic_role(store, id);

    // Check 1: Focusable inside aria-hidden subtree (skip inert / non-rendered subtrees).
    if hidden && !inert && !vis_hidden && focusable && !disabled {
        issues.push(A11yIssueWire {
            node_id: id,
            severity: A11ySeverity::Error,
            code: "HIDDEN_FOCUSABLE".to_owned(),
            message: "focusable element is inside an aria-hidden subtree".to_owned(),
        });
    }

    let painted_active = !hidden && !inert && !vis_hidden && !zero_opacity;
    let next_depth = if painted_active {
        let rect = (ctx.layout_of)(id);
        let explicit_label = a11y
            .as_ref()
            .map(|a| a.label().trim().to_owned())
            .filter(|s| !s.is_empty());
        let name = explicit_label
            .clone()
            .unwrap_or_else(|| collect_subtree_text(store, ctx.styles, id, 0, vis_hidden));

        let interactive = is_interactive_target(store, id);
        let requires_name = interactive
            || matches!(
                role_opt,
                Some(AriaRole::Image | AriaRole::Dialog | AriaRole::AlertDialog)
            );

        // Check 2: Interactive or media element missing accessible name.
        if requires_name && name.trim().is_empty() {
            let role_name = role_opt.map(AriaRole::as_aria_str).unwrap_or(primary);
            issues.push(A11yIssueWire {
                node_id: id,
                severity: A11ySeverity::Error,
                code: "MISSING_NAME".to_owned(),
                message: format!("<{role_name}> has no accessible label or visible text"),
            });
        }

        // Check 3: Small pointer target (< 24x24 pt) on interactive controls, counting the hit
        // area a `hit_outset` adds around the box (exempting inline prose links per WCAG 2.5.8).
        if interactive
            && !disabled
            && !pe_none
            && !is_inline_prose_link(store, ctx.styles, id, role_opt)
            && let Some(r) = rect
            && r.width > 0.0
            && r.height > 0.0
            && let Some(message) =
                small_target_message(r.width, r.height, HitOutset::read(store, id))
        {
            issues.push(A11yIssueWire {
                node_id: id,
                severity: A11ySeverity::Warning,
                code: "SMALL_TOUCH_TARGET".to_owned(),
                message,
            });
        }

        // Check 4: A control that is only part of the name of another one. The outer one is what has to change.
        if interactive
            && let Some(outer) = hidden_by(store, id)
            && !issues.iter().any(|issue| issue.node_id == outer && issue.code == "HIDES_CONTROL")
        {
            issues.push(A11yIssueWire {
                node_id: outer,
                severity: A11ySeverity::Error,
                code: "HIDES_CONTROL".to_owned(),
                message: format!(
                    "screen readers do not reach `{}` in here, because this is a control itself; if it only passes \
                     presses on, give it `AriaRole::Presentation`",
                    name.trim()
                ),
            });
        }

        // Check 5: Heading hierarchy skip (e.g. h1 -> h3).
        if matches!(role_opt, Some(AriaRole::Heading)) {
            let lvl = a11y.as_ref().and_then(|a| a.level()).unwrap_or(2);
            if let Some(prev) = *last_heading_level
                && lvl > prev.saturating_add(1)
            {
                issues.push(A11yIssueWire {
                    node_id: id,
                    severity: A11ySeverity::Warning,
                    code: "HEADING_SKIP".to_owned(),
                    message: format!("heading level skipped from h{prev} to h{lvl}"),
                });
            }
            *last_heading_level = Some(lvl);
        }

        // Check 6: WCAG text contrast against effective ancestor background.
        if let Some(txt) = store.try_row::<TextContent>(id)
            && !txt.text().trim().is_empty()
            && let Some(typo) = resolve_typography(store, id)
        {
            let fg = composite_over(typo.0, bg);
            let ratio = wcag_contrast_ratio(fg, bg);
            let is_large = typo.1 >= 18.0 || (typo.1 >= 14.0 && typo.2 >= 700);
            let min_ratio = if is_large {
                MIN_CONTRAST_LARGE
            } else {
                MIN_CONTRAST_NORMAL
            };
            if ratio < min_ratio {
                issues.push(A11yIssueWire {
                    node_id: id,
                    severity: if ratio < 3.0 {
                        A11ySeverity::Error
                    } else {
                        A11ySeverity::Warning
                    },
                    code: "LOW_CONTRAST".to_owned(),
                    message: format!(
                        "text contrast {:.2}:1 is below WCAG AA {:.1}:1 ({} on {})",
                        ratio,
                        min_ratio,
                        fmt_hex(fg),
                        fmt_hex(bg)
                    ),
                });
            }
        }

        // Emit semantic tree node for root, semantic roles, interactive nodes, labeled nodes, or text.
        let has_text = store
            .try_row::<TextContent>(id)
            .is_some_and(|t| !t.text().trim().is_empty());
        let is_semantic = id == NodeId::ROOT
            || role_opt.is_some()
            || explicit_label.is_some()
            || interactive
            || has_text;
        if is_semantic {
            let mut states = Vec::new();
            if let Some(ref a) = a11y {
                if a.modal() {
                    states.push("modal".to_owned());
                }
                if a.invalid() {
                    states.push("invalid".to_owned());
                }
                if a.busy() {
                    states.push("busy".to_owned());
                }
                if a.read_only() {
                    states.push("readonly".to_owned());
                }
                if a.required() {
                    states.push("required".to_owned());
                }
                match a.checked() {
                    Some(AriaTriState::True) => states.push("checked".to_owned()),
                    Some(AriaTriState::Mixed) => states.push("mixed".to_owned()),
                    _ => {}
                }
                if matches!(a.expanded(), Some(AriaTriState::True)) {
                    states.push("expanded".to_owned());
                }
                if matches!(a.pressed(), Some(AriaTriState::True)) {
                    states.push("pressed".to_owned());
                }
                if matches!(a.selected(), Some(AriaTriState::True)) {
                    states.push("selected".to_owned());
                }
            }
            let role_label = role_opt
                .map(AriaRole::as_aria_str)
                .unwrap_or(if id == NodeId::ROOT {
                    "root"
                } else if has_text {
                    "text"
                } else {
                    "generic"
                })
                .to_owned();
            nodes.push(A11yNodeWire {
                node_id: id,
                depth,
                role: role_label,
                name: truncate_name(&name),
                focusable,
                disabled,
                level: a11y.as_ref().and_then(|a| a.level()),
                states,
                rect,
            });
            depth.saturating_add(1)
        } else {
            depth
        }
    } else {
        depth
    };

    for &child in store.children(id) {
        walk_a11y(
            store,
            ctx,
            child,
            next_depth,
            hidden,
            inert,
            vis_hidden,
            zero_opacity,
            pe_none,
            bg,
            nodes,
            issues,
            last_heading_level,
            seen_test_ids,
        );
    }
}

fn collect_subtree_text(
    store: &NodeStore,
    styles: &dyn SemanticStyleOracle,
    id: NodeId,
    depth: usize,
    ancestor_vis_hidden: bool,
) -> String {
    if depth > 8 || !store.is_live(id) {
        return String::new();
    }
    if depth > 0
        && (styles.is_display_none(store, id)
            || store.try_row::<Interaction>(id).is_some_and(|i| i.inert())
            || store
                .try_row::<Accessibility>(id)
                .is_some_and(|a| a.hidden() || a.until_found()))
    {
        return String::new();
    }
    let vis_hidden = if depth == 0 {
        ancestor_vis_hidden
    } else {
        styles.visibility(store, id).resolve(ancestor_vis_hidden)
    };
    if !vis_hidden
        && let Some(txt) = store.try_row::<TextContent>(id)
    {
        let s = txt.text().trim();
        if !s.is_empty() {
            return s.to_owned();
        }
    }
    let mut parts = Vec::new();
    for &child in store.children(id) {
        let piece = collect_subtree_text(store, styles, child, depth + 1, vis_hidden);
        if !piece.is_empty() {
            parts.push(piece);
        }
    }
    parts.join(" ")
}

fn resolve_typography(store: &NodeStore, id: NodeId) -> Option<(Rgba, f32, u16)> {
    let mut cur = Some(id);
    for _ in 0..64 {
        let nid = cur?;
        if let Some(t) = store.try_row::<Typography>(nid) {
            return Some((t.color(), t.font_size(), t.font_weight()));
        }
        cur = store.parent(nid).filter(|p| !p.is_null());
    }
    None
}

fn composite_over(fg: Rgba, bg: Rgba) -> Rgba {
    let a = f32::from(fg.a()) / 255.0;
    if a >= 0.999 {
        return fg;
    }
    let inv = 1.0 - a;
    let r = (f32::from(fg.r()) * a + f32::from(bg.r()) * inv)
        .round()
        .clamp(0.0, 255.0) as u8;
    let g = (f32::from(fg.g()) * a + f32::from(bg.g()) * inv)
        .round()
        .clamp(0.0, 255.0) as u8;
    let b = (f32::from(fg.b()) * a + f32::from(bg.b()) * inv)
        .round()
        .clamp(0.0, 255.0) as u8;
    Rgba::new(r, g, b, 255)
}

/// WCAG 2.x contrast ratio (`1.0..=21.0`) between two opaque store colors.
fn wcag_contrast_ratio(fg: Rgba, bg: Rgba) -> f32 {
    nativeview_abi::wcag_contrast_ratio(fg.into(), bg.into())
}

fn fmt_hex(c: Rgba) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

fn truncate_name(s: &str) -> String {
    let trimmed = s.trim();
    let mut chars = trimmed.chars();
    let out: String = chars.by_ref().take(64).collect();
    if chars.next().is_some() {
        format!("{out}…")
    } else {
        out
    }
}

#[cfg(test)]
mod tests;
