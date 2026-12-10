//! Rendered-tree accessibility audits over a committed [`NodeStore`].

use nativeview_abi::ColorRgba;
use nativeview_tables::effective_text_color;
use nativeview_tables::tables::{
    is_node_display_none, is_subtree_display_none, Accessibility, AriaTriState, TextContent, Visual,
};
use nativeview_store::{NodeId, NodeStore, Rgba, SemanticColorBindings, SemanticColorSlot};

use crate::theme::{composite, wcag_contrast};

/// One visible text run or state indicator below the requested contrast.
#[derive(Debug, Clone, PartialEq)]
pub struct ContrastViolation {
    /// Node in the [`NodeStore`] that failed the contrast check.
    pub node: NodeId,
    /// The text run, or the indicator's state (`checked` / `selected` / `pressed`).
    pub text: String,
    /// Computed WCAG 2.1 contrast ratio (`1.0..=21.0`).
    pub ratio: f64,
    /// Effective composited foreground color.
    pub fg: ColorRgba,
    /// Effective composited background color.
    pub bg: ColorRgba,
}

/// The color a `Visual` channel actually paints: its store-native semantic token binding resolved
/// against the node's active palette (theme flips swap palettes without rewriting `Visual` rows),
/// else the row's own color.
fn painted(
    store: &NodeStore,
    n: NodeId,
    raw: Rgba,
    slot: fn(SemanticColorBindings) -> SemanticColorSlot,
) -> ColorRgba {
    store
        .semantic_color_bindings(n)
        .and_then(|b| store.resolve_semantic_color(n, slot(b)))
        .unwrap_or_else(|| ColorRgba::from(raw))
}

/// Painted background behind `from` (inclusive) up the ancestor chain: translucent layers are
/// composited over the nearest opaque one (white when none). `None` when any ancestor is faded
/// (`opacity < 1`, i.e. disabled content, exempt as in WCAG 1.4.3 / 1.4.11).
fn effective_background(store: &NodeStore, from: Option<NodeId>, layers: &mut Vec<ColorRgba>) -> Option<ColorRgba> {
    layers.clear();
    let mut opaque = false;
    let mut cur = from;
    while let Some(n) = cur {
        if let Some(v) = store.try_row::<Visual>(n) {
            if v.opacity() < 1.0 {
                return None;
            }
            let bg = painted(store, n, v.background(), |b| b.background);
            if !opaque && bg.a > 0 {
                layers.push(bg);
                opaque = bg.a == u8::MAX;
            }
        }
        cur = store.parent(n);
    }
    Some(layers.iter().rev().fold(ColorRgba::WHITE, |under, &over| composite(over, under)))
}

/// Every visible text run whose effective (inherited) color is below `min` WCAG contrast
/// against its effective painted background.
pub fn text_contrast_violations(store: &NodeStore, min: f64) -> Vec<ContrastViolation> {
    let mut out = Vec::new();
    let mut layers = Vec::new();
    for id in store.live_nodes() {
        let Some(text) = store.try_row::<TextContent>(id) else { continue };
        if text.text().trim().is_empty() || is_subtree_display_none(store, id) {
            continue;
        }
        let Some(bg) = effective_background(store, Some(id), &mut layers) else { continue };
        let fg = composite(ColorRgba::from(effective_text_color(store, id)), bg);
        let ratio = wcag_contrast(fg, bg);
        if ratio < min {
            out.push(ContrastViolation { node: id, text: text.text().to_owned(), ratio, fg, bg });
        }
    }
    out
}

/// The boundary a node paints: its border when bordered, else a non-transparent fill.
fn painted_mark(store: &NodeStore, n: NodeId) -> Option<ColorRgba> {
    let v = store.try_row::<Visual>(n)?;
    let border = painted(store, n, v.border_color(), |b| b.border_color);
    let fill = painted(store, n, v.background(), |b| b.background);
    let mark = if v.border_width() > 0.0 && border.a > 0 { border } else { fill };
    (mark.a > 0).then_some(mark)
}

/// `true` when `n` and its subtree paint nothing visible (`display: none` or faded).
fn is_hidden(store: &NodeStore, n: NodeId) -> bool {
    is_node_display_none(store, n) || store.try_row::<Visual>(n).is_some_and(|v| v.opacity() < 1.0)
}

/// The boundary carrying `id`'s state: `id`'s own when it paints a border or fill (a tab,
/// radio, or option pill: a painted child such as a badge must never mask a borderless tab),
/// else, for a transparent wrapper (checkbox, switch), its first visible painted descendant in
/// document order (the box or track; the thumb inside a track is never judged).
fn indicator_mark(store: &NodeStore, id: NodeId) -> Option<ColorRgba> {
    if let Some(mark) = painted_mark(store, id) {
        return Some(mark);
    }
    let mut stack: Vec<NodeId> = store.children(id).iter().rev().copied().collect();
    while let Some(n) = stack.pop() {
        if is_hidden(store, n) {
            continue;
        }
        if let Some(mark) = painted_mark(store, n) {
            return Some(mark);
        }
        stack.extend(store.children(n).iter().rev());
    }
    None
}

/// WCAG 1.4.11: every visible `checked` / `selected` / `pressed` node must show its state through
/// a boundary of at least `min` contrast against the page background the control sits on: the
/// node's own border or fill when it paints one, else its first visible painted indicator
/// descendant. A control painting nothing at all fails at 1:1.
pub fn indicator_contrast_violations(store: &NodeStore, min: f64) -> Vec<ContrastViolation> {
    let mut out = Vec::new();
    let mut layers = Vec::new();
    for id in store.live_nodes() {
        let Some(a) = store.try_row::<Accessibility>(id) else { continue };
        let state = match (a.checked(), a.selected(), a.pressed()) {
            (Some(AriaTriState::True | AriaTriState::Mixed), ..) => "checked",
            (_, Some(AriaTriState::True), _) => "selected",
            (.., Some(AriaTriState::True | AriaTriState::Mixed)) => "pressed",
            _ => continue,
        };
        if is_subtree_display_none(store, id) {
            continue;
        }
        // Faded (disabled) indicators are exempt.
        if effective_background(store, Some(id), &mut layers).is_none() {
            continue;
        }
        let Some(page) = effective_background(store, store.parent(id), &mut layers) else { continue };
        let (ratio, fg, bg) = match indicator_mark(store, id) {
            Some(mark) => {
                let fg = composite(mark, page);
                (wcag_contrast(fg, page), fg, page)
            }
            None => (1.0, page, page),
        };
        if ratio < min {
            out.push(ContrastViolation { node: id, text: state.to_owned(), ratio, fg, bg });
        }
    }
    out
}

/// ARIA roles whose element must keep a visible edge in Forced Colors (Windows High Contrast):
/// the browser repaints only *reserved* borders with system colors (`ButtonBorder`,
/// `CanvasText`, …), so a role node with `border_width == 0` loses its boundary entirely.
pub const FORCED_COLORS_BOUNDARY_ROLES: &[&str] =
    &["button", "menuitem", "menu", "option", "listbox", "tab", "dialog", "tooltip", "combobox"];

/// Visible nodes with a [`FORCED_COLORS_BOUNDARY_ROLES`] role and no reserved border on the
/// node or on its single-child wrapper chain (a trigger wrapping one bordered `Button`), as
/// `(node, role)`.
pub fn forced_colors_boundary_violations(store: &NodeStore) -> Vec<(NodeId, &'static str)> {
    let has_border = |n: NodeId| store.try_row::<Visual>(n).is_some_and(|v| v.border_width() >= 1.0);
    let edged = |mut n: NodeId| loop {
        if has_border(n) {
            return true;
        }
        match store.children(n) {
            [only] => n = *only,
            _ => return false,
        }
    };
    store
        .live_nodes()
        .filter_map(|id| {
            let role = store.try_row::<Accessibility>(id)?.role()?.as_aria_str();
            let needs_edge = FORCED_COLORS_BOUNDARY_ROLES.contains(&role)
                && !is_subtree_display_none(store, id)
                && !edged(id);
            needs_edge.then_some((id, role))
        })
        .collect()
}
