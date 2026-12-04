//! Cross-browser CSS Anchor Positioning (`anchor-name`, `position-anchor`, `position-area`,
//! `position-try-fallbacks`) for `nv.overlay` nodes plus a cleanup-safe `getBoundingClientRect()`
//! and [`nativeview_layout::overlay::compute_overlay_position`] fallback on `wasm32` when native CSS
//! Anchor Positioning is unsupported or `OverlayFlags::AUTO_SIZE` is active.

use nativeview_abi::table::effect;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, TableStorage};
use nativeview_tables::tables::{
    DebugId, Layout, Overlay, OverlayFlags, OverlayLayer, OverlayPlacement, Side, Transform,
};

use crate::css::write_px;

/// Inline CSS properties managed by the JS anchor positioning fallback.
pub const FALLBACK_STYLE_PROPS: [&str; 8] = [
    "position",
    "position-area",
    "margin",
    "left",
    "top",
    "min-width",
    "max-width",
    "max-height",
];

/// Applies the canonical overlay fallback sync + inline `style` + `data-nv-overlay` update
/// sequence in strict order:
/// 1. Sync/remove JS anchor fallback state FIRST so exiting fallback clears old positioning
///    properties before fresh author inline styles are written.
/// 2. Write (or remove) the element's freshly computed `style` attribute.
/// 3. Sync the `data-nv-overlay` attribute.
#[inline]
pub fn apply_overlay_and_inline_style(
    store: &NodeStore,
    id: NodeId,
    inline_style: &str,
    sync_fallback: impl FnOnce(Option<&nativeview_tables::tables::OverlayRef<'_>>),
    set_inline_style: impl FnOnce(&str),
    set_overlay_attr: impl FnOnce(Option<&'static str>),
) {
    let ov = store.try_row::<Overlay>(id);
    sync_fallback(ov.as_ref());
    set_inline_style(inline_style);
    if let Some(ov) = ov {
        let state = if ov.options().contains(OverlayFlags::OPEN) {
            "open"
        } else {
            "closed"
        };
        set_overlay_attr(Some(state));
    } else {
        set_overlay_attr(None);
    }
}

/// Sanitizes an arbitrary DOM `id` into a valid CSS `<dashed-ident>` (`--nv-a-<ident>`).
pub fn write_anchor_ident(raw_id: &str, out: &mut String) {
    crate::document_host::scope::write_scoped_anchor_ident(None, raw_id, out);
}

/// Sanitizes `raw_id` into a surface-scoped CSS `<dashed-ident>` (`--nv-a-[<scope>--]<ident>`).
pub fn write_anchor_ident_scoped(id_scope: Option<&str>, raw_id: &str, out: &mut String) {
    crate::document_host::scope::write_scoped_anchor_ident(id_scope, raw_id, out);
}

/// Maps [`OverlayPlacement`] to its exact CSS Anchor Positioning `position-area` value.
///
/// Centered placements use `span-all` (not `center`): a `center` area limits the containing
/// block to the anchor's own column/row, so content wider than a small trigger (a tooltip on a
/// 50px button) wraps word-by-word. `span-all` gives the whole track and defaults to
/// `anchor-center` alignment, keeping the overlay centered on the anchor.
#[inline]
pub const fn css_position_area(placement: OverlayPlacement) -> &'static str {
    match placement {
        OverlayPlacement::Top => "top span-all",
        OverlayPlacement::TopStart => "top span-right",
        OverlayPlacement::TopEnd => "top span-left",
        OverlayPlacement::Bottom => "bottom span-all",
        OverlayPlacement::BottomStart => "bottom span-right",
        OverlayPlacement::BottomEnd => "bottom span-left",
        OverlayPlacement::Left => "left span-all",
        OverlayPlacement::LeftStart => "left span-bottom",
        OverlayPlacement::LeftEnd => "left span-top",
        OverlayPlacement::Right => "right span-all",
        OverlayPlacement::RightStart => "right span-bottom",
        OverlayPlacement::RightEnd => "right span-top",
    }
}

/// Returns `true` when `dom_id` is referenced by at least one live [`Overlay::anchor_id`] in
/// `store` (O(1) zero-work fast path when no `Overlay` rows exist).
pub fn is_referenced_overlay_anchor(store: &NodeStore, dom_id: &str) -> bool {
    if dom_id.is_empty() {
        return false;
    }
    let Some(TableStorage {
        owners, row_count, ..
    }) = store.table_storage(Overlay::slot())
    else {
        return false;
    };
    if row_count == 0 {
        return false;
    }
    owners.iter().take(row_count).any(|&oid| {
        !oid.is_null()
            && store.is_live(oid)
            && store
                .try_row::<Overlay>(oid)
                .is_some_and(|ov| ov.anchor_id() == dom_id)
    })
}

/// Emits CSS Anchor Positioning declarations (`anchor-name` on referenced anchors; `position:fixed`,
/// `position-anchor`, `position-area`, `position-try-fallbacks`, anchor-facing offset margin, or
/// closed hiding on [`Overlay`] nodes).
pub fn write_overlay_anchor_css(store: &NodeStore, id: NodeId, out: &mut String) {
    write_overlay_anchor_css_scoped(store, id, None, out);
}

/// Same as [`write_overlay_anchor_css`], prefixing anchor names with `id_scope` when `Some` so
/// sibling/nested surfaces never collide even in browsers lacking `anchor-scope`.
pub fn write_overlay_anchor_css_scoped(
    store: &NodeStore,
    id: NodeId,
    id_scope: Option<&str>,
    out: &mut String,
) {
    if let Some(dbg) = store.try_row::<DebugId>(id) {
        let dom_id = dbg.id();
        if is_referenced_overlay_anchor(store, dom_id) {
            out.push_str("anchor-name:");
            write_anchor_ident_scoped(id_scope, dom_id, out);
            out.push(';');
        }
    }
    let Some(ov) = store.try_row::<Overlay>(id) else {
        return;
    };
    let opts = ov.options();
    if !opts.contains(OverlayFlags::OPEN) {
        out.push_str("display:none;");
        return;
    }
    out.push_str("position:fixed;");
    let anchor_id = ov.anchor_id();
    if !anchor_id.is_empty() {
        out.push_str("position-anchor:");
        write_anchor_ident_scoped(id_scope, anchor_id, out);
        out.push_str(";position-area:");
        out.push_str(css_position_area(ov.placement()));
        out.push(';');
        let off = ov.offset_px();
        if off.is_finite() && off != 0.0 {
            let prop = match ov.placement().side() {
                Side::Top => "margin-bottom:",
                Side::Bottom => "margin-top:",
                Side::Left => "margin-right:",
                Side::Right => "margin-left:",
            };
            out.push_str(prop);
            write_px(off, out);
            out.push(';');
        }
        if opts.contains(OverlayFlags::FLIP) {
            out.push_str("position-try-fallbacks:flip-block,flip-inline,flip-block flip-inline;");
        }
        let auto_size = opts.contains(OverlayFlags::AUTO_SIZE);
        if auto_size {
            out.push_str("min-width:anchor-size(width);");
        }
        write_viewport_clamped_overlay_bounds(store, id, 16, !auto_size, out);
    } else if ov.layer() == OverlayLayer::Modal {
        let layout = store.try_row::<Layout>(id);
        let has_explicit_inset = layout.as_ref().is_some_and(|l| {
            !l.inset_top().is_auto()
                || !l.inset_right().is_auto()
                || !l.inset_bottom().is_auto()
                || !l.inset_left().is_auto()
        });
        if !has_explicit_inset {
            out.push_str("inset:16px;margin:auto;");
            if layout.as_ref().is_none_or(|l| l.width().is_auto()) {
                out.push_str("width:fit-content;");
            }
            if layout.as_ref().is_none_or(|l| l.height().is_auto()) {
                out.push_str("height:fit-content;");
            }
            write_viewport_clamped_overlay_bounds(store, id, 32, true, out);
        }
    }
}

fn write_viewport_clamped_overlay_bounds(
    store: &NodeStore,
    id: NodeId,
    margin_px: u32,
    clamp_min_width: bool,
    out: &mut String,
) {
    use core::fmt::Write as _;
    use nativeview_tables::tables::{Overflow, Visual};

    let layout = store.try_row::<Layout>(id);
    match layout.as_ref().map(|l| l.max_width()) {
        Some(len) if len.is_points() => {
            out.push_str("max-width:min(");
            write_px(len.value(), out);
            let _ = write!(out, ",calc(100vw - {margin_px}px));");
        }
        Some(len) if len.is_percent() => {
            out.push_str("max-width:min(");
            crate::css::write_compact_length(len, out);
            let _ = write!(out, ",calc(100vw - {margin_px}px));");
        }
        _ => {
            let _ = write!(out, "max-width:calc(100vw - {margin_px}px);");
        }
    }
    match layout.as_ref().map(|l| l.max_height()) {
        Some(len) if len.is_points() => {
            out.push_str("max-height:min(");
            write_px(len.value(), out);
            let _ = write!(out, ",calc(100dvh - {margin_px}px));");
        }
        Some(len) if len.is_percent() => {
            out.push_str("max-height:min(");
            crate::css::write_compact_length(len, out);
            let _ = write!(out, ",calc(100dvh - {margin_px}px));");
        }
        _ => {
            let _ = write!(out, "max-height:calc(100dvh - {margin_px}px);");
        }
    }
    if clamp_min_width
        && let Some(len) = layout.as_ref().map(|l| l.min_width())
        && len.is_points()
        && len.value() > 0.0
    {
        out.push_str("min-width:min(");
        write_px(len.value(), out);
        let _ = write!(out, ",calc(100vw - {margin_px}px));");
    }
    let has_overflow_y = store
        .try_row::<Visual>(id)
        .is_some_and(|v| v.overflow_y() != Overflow::Visible);
    if !has_overflow_y {
        out.push_str("overflow-y:auto;");
    }
}

/// Pure decision for whether an open anchored [`Overlay`] requires the JS
/// `getBoundingClientRect()` + `compute_overlay_position` positioning pass.
#[inline]
pub const fn needs_js_anchor_fallback(
    supports_css_anchor: bool,
    has_anchor: bool,
    opts: OverlayFlags,
) -> bool {
    has_anchor
        && opts.contains(OverlayFlags::OPEN)
        && (!supports_css_anchor || opts.contains(OverlayFlags::AUTO_SIZE))
}

/// Pure gate deciding whether a committed frame can affect anchored overlay fallback geometry.
///
/// Prevents unrelated 120 Hz `COMPOSITE`-only animations (`opacity`, `z_index`, or transforms on
/// non-anchor subtrees) from forcing synchronous `getBoundingClientRect()` reflows.
pub fn should_reposition_overlay_anchors(
    has_fallback_entries: bool,
    fallback_dirty: bool,
    scroll_synced: bool,
    store: &NodeStore,
    changes: &ChangeSet,
    anchor_targets: &nativeview_abi::hash::HashMap<NodeId, NodeId>,
) -> bool {
    if !has_fallback_entries {
        return false;
    }
    if fallback_dirty
        || scroll_synced
        || !changes.created.is_empty()
        || !changes.removed.is_empty()
        || !changes.children.is_empty()
        || (changes.effects_union() & (effect::LAYOUT | effect::MEASURE | effect::REALIZE)) != 0
        || changes.table(Overlay::slot()).is_some()
        || changes.table(DebugId::slot()).is_some()
    {
        return true;
    }
    if let Some(tf_tc) = changes.table(Transform::slot()) {
        let tf_touched =
            |nid: NodeId| tf_tc.nodes.contains(&nid) || tf_tc.detached.contains(&nid);
        for &anchor_id in anchor_targets.values() {
            let mut cur = Some(anchor_id);
            for _ in 0..nativeview_layout::MAX_TREE_DEPTH {
                let Some(nid) = cur else {
                    break;
                };
                if tf_touched(nid) {
                    return true;
                }
                cur = store.parent(nid).filter(|&p| p != nid);
            }
        }
    }
    false
}

#[cfg(target_arch = "wasm32")]
pub(crate) use live::OverlayAnchorFallbackManager;

#[cfg(target_arch = "wasm32")]
mod live {
    use std::cell::RefCell;
    use std::rc::Rc;

    use nativeview_abi::hash::HashMap;
    use nativeview_layout::overlay::{
        PositionOptions, Rect, Size, Viewport as OverlayViewport, compute_overlay_position,
    };
    use nativeview_store::{NodeId, NodeStore};
    use nativeview_tables::tables::{Overlay, OverlayFlags};
    use wasm_bindgen::JsCast;
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::prelude::wasm_bindgen;

    use super::needs_js_anchor_fallback;
    use crate::css::write_px;
    use crate::events::DomListenerGuard;

    #[wasm_bindgen(inline_js = "
export function nv_supports_css_anchor() {
  return typeof CSS !== 'undefined'
    && typeof CSS.supports === 'function'
    && CSS.supports('anchor-name', '--a')
    && CSS.supports('position-area', 'bottom center');
}
")]
    extern "C" {
        fn nv_supports_css_anchor() -> bool;
    }

    use super::FALLBACK_STYLE_PROPS;

    fn clear_fallback_styles(el: &web_sys::Element) {
        if let Some(html_el) = el.dyn_ref::<web_sys::HtmlElement>() {
            let style = html_el.style();
            for prop in FALLBACK_STYLE_PROPS {
                let _ = style.remove_property(prop);
            }
        }
    }

    #[derive(Clone)]
    struct FallbackEntry {
        el: web_sys::Element,
        anchor_id: String,
        opts: PositionOptions,
    }

    /// Owns active `getBoundingClientRect()` fallback registrations and a single pair of shared
    /// capture-scroll + resize listeners that detach automatically when empty or dropped.
    pub(crate) struct OverlayAnchorFallbackManager {
        supports_css_anchor: bool,
        entries: Rc<RefCell<HashMap<NodeId, FallbackEntry>>>,
        dirty: bool,
        listeners: Option<[DomListenerGuard; 2]>,
    }

    impl Default for OverlayAnchorFallbackManager {
        fn default() -> Self {
            Self {
                supports_css_anchor: nv_supports_css_anchor(),
                entries: Rc::new(RefCell::new(HashMap::default())),
                dirty: false,
                listeners: None,
            }
        }
    }

    impl OverlayAnchorFallbackManager {
        #[inline]
        pub(crate) fn is_empty(&self) -> bool {
            self.entries.borrow().is_empty()
        }

        #[inline]
        pub(crate) fn take_dirty(&mut self) -> bool {
            std::mem::replace(&mut self.dirty, false)
        }

        pub(crate) fn remove(&mut self, id: NodeId) {
            let (removed, empty) = {
                let mut map = self.entries.borrow_mut();
                let removed = map.remove(&id);
                (removed, map.is_empty())
            };
            if let Some(entry) = removed {
                clear_fallback_styles(&entry.el);
            }
            if empty {
                self.dirty = false;
                self.listeners = None;
            }
        }

        pub(crate) fn clear(&mut self) {
            let drained: Vec<FallbackEntry> = self
                .entries
                .borrow_mut()
                .drain()
                .map(|(_, entry)| entry)
                .collect();
            for entry in drained {
                clear_fallback_styles(&entry.el);
            }
            self.dirty = false;
            self.listeners = None;
        }

        pub(crate) fn sync_node(&mut self, store: &NodeStore, id: NodeId, el: &web_sys::Element) {
            let Some(ov) = store.try_row::<Overlay>(id) else {
                self.remove(id);
                return;
            };
            let opts = ov.options();
            let anchor_id = ov.anchor_id();
            if !needs_js_anchor_fallback(self.supports_css_anchor, !anchor_id.is_empty(), opts) {
                self.remove(id);
                return;
            }
            let entry = FallbackEntry {
                el: el.clone(),
                anchor_id: anchor_id.to_owned(),
                opts: PositionOptions {
                    placement: ov.placement(),
                    offset: ov.offset_px(),
                    viewport_padding: ov.viewport_padding_px(),
                    flip: opts.contains(OverlayFlags::FLIP),
                    shift: opts.contains(OverlayFlags::SHIFT),
                    auto_size: opts.contains(OverlayFlags::AUTO_SIZE),
                    fallback_placements: Vec::new(),
                },
            };
            self.entries.borrow_mut().insert(id, entry);
            self.dirty = true;
            self.ensure_listeners();
        }

        pub(crate) fn reposition_all(&self) {
            let entries = self.entries.borrow();
            reposition_entries(&entries);
        }

        fn ensure_listeners(&mut self) {
            if self.listeners.is_some() {
                return;
            }
            let Some(win) = web_sys::window() else {
                return;
            };
            let target: web_sys::EventTarget = win.into();
            let make = |name: &'static str, capture: bool| {
                let entries = Rc::clone(&self.entries);
                let cb = Closure::<dyn Fn(web_sys::Event)>::new(move |_| {
                    if let Ok(map) = entries.try_borrow() {
                        reposition_entries(&map);
                    }
                });
                DomListenerGuard::attach(target.clone(), name, capture, cb)
            };
            self.listeners = Some([make("scroll", true), make("resize", false)]);
        }
    }

    /// Resolves the anchor `id` inside the overlay's own mount root, skipping nested
    /// `[data-nv-root]` descendants and applying `data-nv-scope` if present
    /// ([INV:web-multi-surface-isolation]).
    fn scoped_anchor(overlay: &web_sys::Element, id: &str) -> Option<web_sys::Element> {
        let root = overlay.closest(crate::document_host::MOUNT_ROOT_SELECTOR).ok()??;
        let scope = root.get_attribute(crate::document_host::MOUNT_ROOT_SCOPE_ATTR);
        let effective = crate::document_host::scope::scope_dom_id(scope.as_deref(), id);
        crate::events::find_owned_by_id(&root, &effective)
    }

    /// Three-phase batched fallback pass eliminating read-after-write layout thrashing across
    /// multiple open overlays and clearing stale `AUTO_SIZE` constraints before re-measuring.
    fn reposition_entries(entries: &HashMap<NodeId, FallbackEntry>) {
        if entries.is_empty() {
            return;
        }
        let Some(win) = web_sys::window() else {
            return;
        };
        // Phase 0: clear stale `AUTO_SIZE` `min-width`/`max-width`/`max-height` before reading natural rects.
        for entry in entries.values() {
            if entry.opts.auto_size
                && entry.el.is_connected()
                && let Some(html_el) = entry.el.dyn_ref::<web_sys::HtmlElement>()
            {
                let style = html_el.style();
                let _ = style.remove_property("min-width");
                let _ = style.remove_property("max-width");
                let _ = style.remove_property("max-height");
            }
        }

        // Phase 1: read-all viewport + `getBoundingClientRect()` measurements (zero DOM writes).
        let vp_w = win.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let vp_h = win.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let viewport = OverlayViewport::new(vp_w, vp_h);
        let mut updates = Vec::with_capacity(entries.len());
        for entry in entries.values() {
            if !entry.el.is_connected() {
                continue;
            }
            let Some(anchor_el) = scoped_anchor(&entry.el, &entry.anchor_id) else {
                continue;
            };
            let Some(html_el) = entry.el.dyn_ref::<web_sys::HtmlElement>() else {
                continue;
            };
            let ar = anchor_el.get_bounding_client_rect();
            let or = entry.el.get_bounding_client_rect();
            let anchor_w = (ar.width() as f32).max(0.0);
            let eff_overlay_w = if entry.opts.auto_size {
                (or.width() as f32).max(anchor_w)
            } else {
                or.width() as f32
            };
            let pos = compute_overlay_position(
                Rect::new(
                    ar.left() as f32,
                    ar.top() as f32,
                    anchor_w,
                    ar.height() as f32,
                ),
                Size::new(eff_overlay_w, or.height() as f32),
                viewport,
                &entry.opts,
            );
            let min_w = (entry.opts.auto_size && anchor_w > 0.0)
                .then(|| pos.max_width.map_or(anchor_w, |mw| anchor_w.min(mw)));
            updates.push((html_el.clone(), pos, min_w));
        }

        // Phase 2: write-all inline positioning styles in one batch.
        let mut buf = String::with_capacity(16);
        for (html_el, pos, min_w) in updates {
            let style = html_el.style();
            let _ = style.set_property("position", "fixed");
            let _ = style.set_property("position-area", "none");
            let _ = style.set_property("margin", "0");
            buf.clear();
            write_px(pos.x, &mut buf);
            let _ = style.set_property("left", &buf);
            buf.clear();
            write_px(pos.y, &mut buf);
            let _ = style.set_property("top", &buf);
            if let Some(mw) = min_w {
                buf.clear();
                write_px(mw, &mut buf);
                let _ = style.set_property("min-width", &buf);
            } else {
                let _ = style.remove_property("min-width");
            }
            if let Some(mw) = pos.max_width {
                buf.clear();
                write_px(mw, &mut buf);
                let _ = style.set_property("max-width", &buf);
            } else {
                let _ = style.remove_property("max-width");
            }
            if let Some(mh) = pos.max_height {
                buf.clear();
                write_px(mh, &mut buf);
                let _ = style.set_property("max-height", &buf);
            } else {
                let _ = style.remove_property("max-height");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use nativeview_store::{ChangeSet, NodeId, NodeStore};
    use nativeview_tables::tables::{Overlay, OverlayFlags, OverlayLayer, OverlayPlacement};

    use super::write_overlay_anchor_css;

    #[test]
    fn auto_size_anchored_overlay_emits_min_width_anchor_size_css() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (auto_node, plain_node) = {
            let mut tx = store.tx();
            let auto_node = tx.create();
            tx.edit::<Overlay>(auto_node)
                .layer(OverlayLayer::Popover)
                .placement(OverlayPlacement::BottomStart)
                .anchor_id("cb-input")
                .options(OverlayFlags::OPEN | OverlayFlags::FLIP | OverlayFlags::AUTO_SIZE);
            let plain_node = tx.create();
            tx.edit::<Overlay>(plain_node)
                .layer(OverlayLayer::Popover)
                .placement(OverlayPlacement::BottomStart)
                .anchor_id("pop-trig")
                .options(OverlayFlags::OPEN | OverlayFlags::FLIP);
            tx.set_children(NodeId::ROOT, &[auto_node, plain_node]);
            tx.commit_into(&mut changes);
            (auto_node, plain_node)
        };

        let mut css_auto = String::new();
        write_overlay_anchor_css(&store, auto_node, &mut css_auto);
        assert!(
            css_auto.contains("min-width:anchor-size(width);"),
            "AUTO_SIZE anchored overlay must emit min-width:anchor-size(width), got: {css_auto}"
        );

        let mut css_plain = String::new();
        write_overlay_anchor_css(&store, plain_node, &mut css_plain);
        assert!(
            !css_plain.contains("min-width:anchor-size(width);"),
            "non-AUTO_SIZE overlay must not emit min-width:anchor-size(width), got: {css_plain}"
        );
        assert!(
            css_plain.contains("max-width:calc(100vw - 16px);")
                && css_plain.contains("max-height:calc(100dvh - 16px);")
                && css_plain.contains("overflow-y:auto;"),
            "anchored overlay must emit viewport max-width/max-height/overflow-y clamps, got: {css_plain}"
        );
    }
}
