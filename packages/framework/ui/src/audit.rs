//! Rendered-tree accessibility audits over a committed [`NodeStore`].

use nve_abi::ColorRgba;
use nve_components::tables::{
    is_node_display_none, is_subtree_display_none, Accessibility, AriaTriState, TextContent, Typography,
    Visual,
};
use nve_store::{NodeId, NodeStore};

use crate::theme::{composite, wcag_contrast};

/// One visible text run or state indicator below the requested contrast.
#[derive(Debug, Clone, PartialEq)]
pub struct ContrastViolation {
    pub node: NodeId,
    /// The text run, or the indicator's state (`checked` / `selected`).
    pub text: String,
    pub ratio: f64,
    pub fg: ColorRgba,
    pub bg: ColorRgba,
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
            let bg = ColorRgba::from_u32(v.background().0);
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
        let mut fg = None;
        let mut cur = Some(id);
        while let (None, Some(n)) = (fg, cur) {
            if let Some(t) = store.try_row::<Typography>(n)
                && t.set() & Typography::SET_COLOR != 0
            {
                fg = Some(ColorRgba::from_u32(t.color().0));
            }
            cur = store.parent(n);
        }
        let Some(bg) = effective_background(store, Some(id), &mut layers) else { continue };
        let fg = composite(fg.unwrap_or(ColorRgba::BLACK), bg);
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
    let border = ColorRgba::from_u32(v.border_color().0);
    let fill = ColorRgba::from_u32(v.background().0);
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

/// WCAG 1.4.11: every visible `checked` / `selected` / `pressed` node must show its state through a boundary
/// of at least `min` contrast against the page background the control sits on: the node's own
/// border or fill when it paints one, else its indicator (see [`indicator_mark`]). A control
/// painting nothing at all fails at 1:1.
pub fn indicator_contrast_violations(store: &NodeStore, min: f64) -> Vec<ContrastViolation> {
    let mut out = Vec::new();
    let mut layers = Vec::new();
    for id in store.live_nodes() {
        let Some(a) = store.try_row::<Accessibility>(id) else { continue };
        let state = match (a.checked(), a.selected(), a.pressed()) {
            (AriaTriState::True | AriaTriState::Mixed, ..) => "checked",
            (_, AriaTriState::True, _) => "selected",
            (.., AriaTriState::True | AriaTriState::Mixed) => "pressed",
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
