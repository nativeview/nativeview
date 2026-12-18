//! Live semantic Accessibility tree projection and automated WCAG 2.x audit (`devtools` feature).
//!
//! Reads directly from core [`NodeStore`] tables (`Accessibility`, `Interaction`, `TextContent`,
//! `Visual`, `Typography`, `DebugId`) plus host-computed bounds and background colors, with zero module
//! dependencies, running identically on Skia, Web, Headless, and TUI hosts.

use std::collections::BTreeMap;

use nativeview_abi::NodeId;
use nativeview_store::{NodeStore, NvTable, Rgba, MAX_TREE_DEPTH};
use nativeview_tables::tables::{
    Accessibility, AriaRole, AriaTriState, DebugId, HitOutset, Interaction, TextContent, Typography,
    Visual,
};

use super::agent::DevToolsContext;
use super::diagnostics::{A11yAuditSnapshot, A11yIssueWire, A11yNodeWire, A11ySeverity};

/// Minimum WCAG 2.2 AA touch/pointer target extent in logical points (2.5.8 Target Size Minimum).
const MIN_TARGET_EXTENT_PT: f32 = 24.0;
const MIN_CONTRAST_NORMAL: f32 = 4.5;
const MIN_CONTRAST_LARGE: f32 = 3.0;

/// The `SMALL_TOUCH_TARGET` message for a `w x h` box grown by `outset`, or `None` when the
/// effective hit area meets the minimum. Suggests the smallest uniform `hit_outset` that does.
fn small_target_message(w: f32, h: f32, outset: HitOutset) -> Option<String> {
    let hit_w = w + f32::from(outset.left) + f32::from(outset.right);
    let hit_h = h + f32::from(outset.top) + f32::from(outset.bottom);
    if hit_w >= MIN_TARGET_EXTENT_PT && hit_h >= MIN_TARGET_EXTENT_PT {
        return None;
    }
    let min = MIN_TARGET_EXTENT_PT as u32;
    let short = (MIN_TARGET_EXTENT_PT - w.min(h)).max(0.0);
    let need = (short / 2.0).ceil() as u32;
    let size = if outset.is_zero() {
        format!("{w:.0}×{h:.0}pt")
    } else {
        format!("{w:.0}×{h:.0}pt with a {hit_w:.0}×{hit_h:.0}pt hit area")
    };
    // The utility class scale is 4px per step: round up to the next class that covers `need`.
    let class = need.div_ceil(4);
    Some(format!(
        "interactive target is {size} (minimum {min}×{min}pt); grow its hit area without \
         changing layout with `.hit_outset({need}.0)` or `hit-outset-{class}`"
    ))
}

/// Builds a semantic Accessibility tree projection and runs automated WCAG checks against `store`.
pub(crate) fn compute_a11y_audit(store: &NodeStore, ctx: &DevToolsContext<'_>) -> A11yAuditSnapshot {
    let mut nodes = Vec::new();
    let mut issues = Vec::new();
    let mut last_heading_level: Option<u8> = None;
    let mut seen_test_ids: BTreeMap<String, Vec<u32>> = BTreeMap::new();

    if store.is_live(NodeId::ROOT) {
        walk_a11y(
            store,
            ctx,
            NodeId::ROOT,
            0,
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
                    message: format!("duplicate test_id `{tid}` shared by {} live nodes", ids.len()),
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
    inherited_bg: Rgba,
    nodes: &mut Vec<A11yNodeWire>,
    issues: &mut Vec<A11yIssueWire>,
    last_heading_level: &mut Option<u8>,
    seen_test_ids: &mut BTreeMap<String, Vec<u32>>,
) {
    if usize::from(depth) > MAX_TREE_DEPTH || !store.is_live(id) {
        return;
    }

    if let Some(dbg) = store.try_row::<DebugId>(id) {
        let tid = dbg.test_id();
        if !tid.is_empty() {
            seen_test_ids.entry(tid.to_owned()).or_default().push(id.raw());
        }
    }

    let background = (ctx.background_of)(store, id).unwrap_or_else(|| {
        Visual::BACKGROUND.get(store.words(id, Visual::slot()).unwrap_or(Visual::DESC.defaults))
    });
    let bg = composite_over(background, inherited_bg);
    let a11y = store.try_row::<Accessibility>(id);
    let inter = store.try_row::<Interaction>(id);
    let explicit_hidden = a11y.as_ref().is_some_and(|a| a.hidden());
    let hidden = ancestor_hidden || explicit_hidden;

    let primary_desc = store.get(id).and_then(|node| store.table_desc(node.primary_slot()));
    let primary = primary_desc.map_or_else(
        || if store.has::<TextContent>(id) { "nv.text" } else { "container" },
        |desc| desc.name,
    );
    let focusable = is_node_focusable(primary, inter.as_ref());
    let disabled = inter.as_ref().is_some_and(|i| i.disabled());
    let role_opt = a11y
        .as_ref()
        .and_then(|a| a.role())
        .or_else(|| AriaRole::try_from_word(primary_desc?.semantic_role?))
        .or_else(|| infer_role(primary));

    // Check 1: Focusable inside aria-hidden subtree.
    if hidden && focusable && !disabled {
        issues.push(A11yIssueWire {
            node_id: id.raw(),
            severity: A11ySeverity::Error,
            code: "HIDDEN_FOCUSABLE".to_owned(),
            message: "focusable element is inside an aria-hidden subtree".to_owned(),
        });
    }

    let next_depth = if !hidden {
        let rect = (ctx.layout_of)(id);
        let explicit_label = a11y
            .as_ref()
            .map(|a| a.label().trim().to_owned())
            .filter(|s| !s.is_empty());
        let name = explicit_label
            .clone()
            .unwrap_or_else(|| collect_subtree_text(store, id, 0));

        let interactive = focusable || role_opt.is_some_and(is_interactive_role);
        let requires_name =
            interactive || matches!(role_opt, Some(AriaRole::Image | AriaRole::Dialog | AriaRole::AlertDialog));

        // Check 2: Interactive or media element missing accessible name.
        if requires_name && name.trim().is_empty() {
            let role_name = role_opt.map(AriaRole::as_aria_str).unwrap_or(primary);
            issues.push(A11yIssueWire {
                node_id: id.raw(),
                severity: A11ySeverity::Error,
                code: "MISSING_NAME".to_owned(),
                message: format!("<{role_name}> has no accessible label or visible text"),
            });
        }

        // Check 3: Small pointer target (< 24x24 pt) on interactive controls, counting the hit
        // area a `hit_outset` adds around the box.
        if interactive
            && !disabled
            && let Some(r) = rect
            && r.width > 0.0
            && r.height > 0.0
            && let Some(message) = small_target_message(r.width, r.height, HitOutset::read(store, id))
        {
            issues.push(A11yIssueWire {
                node_id: id.raw(),
                severity: A11ySeverity::Warning,
                code: "SMALL_TOUCH_TARGET".to_owned(),
                message,
            });
        }

        // Check 4: Heading hierarchy skip (e.g. h1 -> h3).
        if matches!(role_opt, Some(AriaRole::Heading)) {
            let lvl = a11y.as_ref().and_then(|a| a.level()).unwrap_or(2);
            if let Some(prev) = *last_heading_level
                && lvl > prev.saturating_add(1)
            {
                issues.push(A11yIssueWire {
                    node_id: id.raw(),
                    severity: A11ySeverity::Warning,
                    code: "HEADING_SKIP".to_owned(),
                    message: format!("heading level skipped from h{prev} to h{lvl}"),
                });
            }
            *last_heading_level = Some(lvl);
        }

        // Check 5: WCAG text contrast against effective ancestor background.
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
                    node_id: id.raw(),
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
                node_id: id.raw(),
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
            bg,
            nodes,
            issues,
            last_heading_level,
            seen_test_ids,
        );
    }
}

fn is_node_focusable(
    primary: &str,
    inter: Option<&nativeview_tables::tables::InteractionRef<'_>>,
) -> bool {
    if let Some(i) = inter {
        if i.focusable() || i.tab_index().is_some_and(|t| t >= 0) {
            return true;
        }
    }
    matches!(
        primary,
        "nv.button"
            | "nv.text_input"
            | "nv.checkbox"
            | "nv.toggle"
            | "nv.slider"
            | "nv.select"
            | "nv.stepper"
            | "nv.segmented_control"
            | "nv.date_picker"
            | "nv.time_picker"
            | "nv.color_picker"
    )
}

fn infer_role(primary: &str) -> Option<AriaRole> {
    match primary {
        "nv.button" => Some(AriaRole::Button),
        "nv.text_input" => Some(AriaRole::TextBox),
        "nv.checkbox" => Some(AriaRole::Checkbox),
        "nv.toggle" => Some(AriaRole::Switch),
        "nv.slider" => Some(AriaRole::Slider),
        "nv.progress" => Some(AriaRole::ProgressBar),
        "nv.text" => Some(AriaRole::Text),
        _ => None,
    }
}

fn is_interactive_role(role: AriaRole) -> bool {
    matches!(
        role,
        AriaRole::Button
            | AriaRole::Link
            | AriaRole::TextBox
            | AriaRole::SearchBox
            | AriaRole::Checkbox
            | AriaRole::Switch
            | AriaRole::Radio
            | AriaRole::Slider
            | AriaRole::ComboBox
            | AriaRole::Tab
            | AriaRole::MenuItem
            | AriaRole::Option
    )
}

fn collect_subtree_text(store: &NodeStore, id: NodeId, depth: usize) -> String {
    if depth > 8 || !store.is_live(id) {
        return String::new();
    }
    if let Some(txt) = store.try_row::<TextContent>(id) {
        let s = txt.text().trim();
        if !s.is_empty() {
            return s.to_owned();
        }
    }
    let mut parts = Vec::new();
    for &child in store.children(id) {
        if store.try_row::<Accessibility>(child).is_some_and(|a| a.hidden()) {
            continue;
        }
        let piece = collect_subtree_text(store, child, depth + 1);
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
    let r = (f32::from(fg.r()) * a + f32::from(bg.r()) * inv).round().clamp(0.0, 255.0) as u8;
    let g = (f32::from(fg.g()) * a + f32::from(bg.g()) * inv).round().clamp(0.0, 255.0) as u8;
    let b = (f32::from(fg.b()) * a + f32::from(bg.b()) * inv).round().clamp(0.0, 255.0) as u8;
    Rgba::new(r, g, b, 255)
}

/// Computes WCAG 2.x relative luminance contrast ratio (`1.0..=21.0`).
pub(crate) fn wcag_contrast_ratio(fg: Rgba, bg: Rgba) -> f32 {
    let l1 = relative_luminance(fg);
    let l2 = relative_luminance(bg);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

fn relative_luminance(c: Rgba) -> f32 {
    fn channel(v: u8) -> f32 {
        let s = f32::from(v) / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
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
mod tests {
    use super::*;
    use crate::{LayoutRect, Viewport};

    #[test]
    fn audit_uses_component_role_until_explicitly_overridden() {
        #[derive(nativeview_store::NvTable)]
        #[nv_table(name = "test.graphic", priority = 1, semantic_role = AriaRole::Image)]
        struct Graphic {
            #[effect(semantics)]
            value: bool,
        }

        nativeview_tables::tables::register_core_tables();
        let mut store = NodeStore::new();
        let (implicit, explicit) = {
            let mut tx = store.tx();
            let implicit = tx.create();
            let explicit = tx.create();
            for id in [implicit, explicit] {
                tx.append_child(NodeId::ROOT, id);
                tx.edit::<Graphic>(id).value(true);
            }
            tx.edit::<Accessibility>(explicit).role(Some(AriaRole::Presentation));
            tx.commit_into(&mut nativeview_store::ChangeSet::default());
            (implicit, explicit)
        };
        let audit = compute_a11y_audit(&store, &DevToolsContext::noop(Viewport::default()));
        assert!(audit.nodes.iter().any(|node| node.node_id == implicit.raw() && node.role == "img"));
        assert_eq!(
            audit
                .issues
                .iter()
                .filter(|issue| issue.code == "MISSING_NAME")
                .map(|issue| issue.node_id)
                .collect::<Vec<_>>(),
            vec![implicit.raw()],
        );
        assert!(!audit.nodes.iter().any(|node| node.node_id == explicit.raw() && node.role == "img"));
    }

    #[test]
    fn wcag_contrast_black_on_white_is_21() {
        let ratio = wcag_contrast_ratio(Rgba::BLACK, Rgba::WHITE);
        assert!((ratio - 21.0).abs() < 0.05, "expected ~21.0, got {ratio}");
        let low = wcag_contrast_ratio(Rgba::new(170, 170, 170, 255), Rgba::WHITE);
        assert!(low < 4.5, "expected < 4.5, got {low}");
    }

    #[test]
    fn audit_flags_missing_name_low_contrast_small_target_and_heading_skip() {
        nativeview_tables::tables::register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = nativeview_store::ChangeSet::default();
        let btn_id;
        let h3_id;
        let txt_id;
        {
            let mut tx = store.tx();
            tx.edit::<Visual>(NodeId::ROOT).background(Rgba::WHITE);

            // Unlabeled small button
            btn_id = tx.create();
            tx.append_child(NodeId::ROOT, btn_id);
            tx.edit::<Accessibility>(btn_id).role(Some(AriaRole::Button));
            tx.edit::<Interaction>(btn_id).focusable(true);

            // Heading h1 -> h3 skip
            let h1 = tx.create();
            tx.append_child(NodeId::ROOT, h1);
            tx.edit::<Accessibility>(h1)
                .role(Some(AriaRole::Heading))
                .level(Some(1))
                .label("Title");

            h3_id = tx.create();
            tx.append_child(NodeId::ROOT, h3_id);
            tx.edit::<Accessibility>(h3_id)
                .role(Some(AriaRole::Heading))
                .level(Some(3))
                .label("Sub");

            // Low-contrast text (#bbb on #fff)
            txt_id = tx.create();
            tx.append_child(NodeId::ROOT, txt_id);
            tx.edit::<TextContent>(txt_id).text("Faint copy");
            tx.edit::<Typography>(txt_id)
                .color(Rgba::new(187, 187, 187, 255));
            tx.commit_into(&mut changes);
        }

        let ctx = DevToolsContext {
            layout_of: &move |id| {
                if id == btn_id {
                    Some(LayoutRect {
                        x: 0.0,
                        y: 0.0,
                        width: 16.0,
                        height: 16.0,
                    })
                } else {
                    None
                }
            },
            ..DevToolsContext::noop(Viewport::default())
        };

        let audit = compute_a11y_audit(&store, &ctx);
        assert!(audit.issues.iter().any(|i| i.node_id == btn_id.raw() && i.code == "MISSING_NAME"));
        let small = audit
            .issues
            .iter()
            .find(|i| i.node_id == btn_id.raw() && i.code == "SMALL_TOUCH_TARGET")
            .expect("16x16 button is too small");
        assert!(small.message.contains("16×16pt"), "{}", small.message);
        assert!(small.message.contains("`.hit_outset(4.0)` or `hit-outset-1`"), "{}", small.message);
        assert!(audit.issues.iter().any(|i| i.node_id == h3_id.raw() && i.code == "HEADING_SKIP"));
        assert!(audit.issues.iter().any(|i| i.node_id == txt_id.raw() && i.code == "LOW_CONTRAST"));
        assert!(audit.error_count >= 2);
        assert!(audit.warning_count >= 2);
        assert!(audit.nodes.iter().any(|n| n.node_id == h3_id.raw() && n.role == "heading"));

        let dark_background = DevToolsContext {
            background_of: &|_, id| (id == NodeId::ROOT).then_some(Rgba::rgb(0, 0, 0)),
            ..ctx
        };
        let audit = compute_a11y_audit(&store, &dark_background);
        assert!(!audit.issues.iter().any(|i| i.node_id == txt_id.raw() && i.code == "LOW_CONTRAST"));
    }

    #[test]
    fn small_target_counts_the_hit_outset_and_suggests_one() {
        assert_eq!(small_target_message(24.0, 24.0, HitOutset::ZERO), None);
        assert_eq!(small_target_message(16.0, 16.0, HitOutset::all(4.0)), None);
        assert_eq!(small_target_message(16.0, 40.0, HitOutset::xy(4.0, 0.0)), None);
        let partial = small_target_message(16.0, 16.0, HitOutset::all(2.0)).expect("still small");
        assert!(partial.contains("16×16pt with a 20×20pt hit area"), "{partial}");
        assert!(partial.contains("`.hit_outset(4.0)` or `hit-outset-1`"), "{partial}");
        let tiny = small_target_message(10.0, 30.0, HitOutset::ZERO).expect("narrow");
        assert!(tiny.contains("`.hit_outset(7.0)` or `hit-outset-2`"), "{tiny}");
        // A one-sided outset that leaves the other axis short still reports.
        assert!(small_target_message(16.0, 16.0, HitOutset::xy(4.0, 0.0)).is_some());
    }
}
