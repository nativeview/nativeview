//! Cross-platform caret and selection bounding-rect geometry for `nativeview-text-input-web`.
//!
//! Pure surface-space coordinate, clipping, password-masking, and union helpers compile on every
//! target (unit-tested natively), while `wasm32` adds live DOM measurement for both rich
//! `<div contenteditable>` fields (via `RichField::selection_client_rect`) and plain `<input>` /
//! `<textarea>` controls (via a persistent, lazily reused offscreen mirror styled strictly from
//! `NodeStore` metrics with zero DOM computed-style readbacks).

#[cfg(any(target_arch = "wasm32", test))]
use nativeview_text_input::TextSelectionRect;

/// Minimal axis-aligned box in client or surface logical pixels.
#[cfg(any(target_arch = "wasm32", test))]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct BoxRect {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

#[cfg(any(target_arch = "wasm32", test))]
impl BoxRect {
    #[inline]
    pub(crate) const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self { x, y, width, height }
    }

    #[inline]
    pub(crate) fn right(self) -> f32 {
        self.x + self.width.max(0.0)
    }

    #[inline]
    pub(crate) fn bottom(self) -> f32 {
        self.y + self.height.max(0.0)
    }
}

/// Converts a raw client-space caret/selection box into a surface-space [`TextSelectionRect`]
/// relative to `surface_root`, clipping to `field_box` and marking `clipped` when outside.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn finalize_web_selection_rect(
    raw_client: BoxRect,
    field_client: BoxRect,
    surface_client: BoxRect,
    is_range: bool,
    rtl: bool,
    composing: bool,
    query_gen: u32,
) -> TextSelectionRect {
    let fin = |v: f32| if v.is_finite() { v } else { 0.0 };
    let (sx, sy) = (fin(surface_client.x), fin(surface_client.y));
    let (fx0, fy0) = (fin(field_client.x) - sx, fin(field_client.y) - sy);
    let (fx1, fy1) = ((fin(field_client.right()) - sx).max(fx0), (fin(field_client.bottom()) - sy).max(fy0));
    let (rx0, ry0) = (fin(raw_client.x) - sx, fin(raw_client.y) - sy);
    let (rx1, ry1) = (fin(raw_client.right()) - sx, fin(raw_client.bottom()) - sy);

    let clipped = rx0 < fx0 - 0.5 || rx1 > fx1 + 0.5 || ry0 < fy0 - 0.5 || ry1 > fy1 + 0.5;
    let x = rx0.clamp(fx0, fx1);
    let y = ry0.clamp(fy0, fy1);
    let x1 = rx1.clamp(fx0, fx1);
    let y1 = ry1.clamp(fy0, fy1);
    let width = if is_range {
        (x1 - x).max(0.0)
    } else {
        fin(raw_client.width).max(2.0)
    };
    let height = (y1 - y).max(if is_range { 0.0 } else { fin(raw_client.height).max(1.0) });

    TextSelectionRect {
        x,
        y,
        width,
        height,
        is_range,
        clipped,
        rtl,
        composing,
        query_gen,
    }
}

/// Masks a password value into `'•'` glyphs and maps `(lo, hi)` byte offsets onto the masked
/// string so raw password characters are NEVER inserted into an offscreen mirror DOM node.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn mask_secure_value_and_bounds(value: &str, lo: usize, hi: usize) -> (String, usize, usize) {
    let lo = value.floor_char_boundary(lo.min(value.len()));
    let hi = value.floor_char_boundary(hi.min(value.len()));
    let before_chars = value[..lo].chars().count();
    let mid_chars = value[lo..hi].chars().count();
    let after_chars = value[hi..].chars().count();
    let total = before_chars + mid_chars + after_chars;
    let mut masked = String::with_capacity(total * '•'.len_utf8());
    for _ in 0..total {
        masked.push('•');
    }
    let unit = '•'.len_utf8();
    (masked, before_chars * unit, (before_chars + mid_chars) * unit)
}

/// Cached typography/layout snapshot for plain `<input>`/`<textarea>` mirror measurement on Web
/// (sourced directly from `NodeStore` to avoid DOM computed-style readbacks).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PlainFieldMetrics {
    pub(crate) font_family: String,
    pub(crate) font_size: f32,
    pub(crate) font_weight: u16,
    pub(crate) font_style: &'static str,
    pub(crate) line_height_px: f32,
    pub(crate) letter_spacing: f32,
    pub(crate) text_align: &'static str,
    pub(crate) border_width: f32,
    pub(crate) multiline: bool,
    pub(crate) secure: bool,
    pub(crate) rtl: bool,
    pub(crate) pad_left: f32,
    pub(crate) pad_top: f32,
    pub(crate) pad_right: f32,
    pub(crate) pad_bottom: f32,
}

impl Default for PlainFieldMetrics {
    fn default() -> Self {
        Self {
            font_family: String::new(),
            font_size: 14.0,
            font_weight: 400,
            font_style: "normal",
            line_height_px: 20.0,
            letter_spacing: 0.0,
            text_align: "start",
            border_width: 0.0,
            multiline: false,
            secure: false,
            rtl: false,
            pad_left: 0.0,
            pad_top: 0.0,
            pad_right: 0.0,
            pad_bottom: 0.0,
        }
    }
}

#[cfg(target_arch = "wasm32")]
struct MirrorDom {
    doc: web_sys::Document,
    mirror: web_sys::HtmlElement,
    before: web_sys::Text,
    marker: web_sys::HtmlElement,
    after: web_sys::Text,
    last_metrics: Option<(PlainFieldMetrics, u32)>,
    last_text_key: Option<(nativeview_abi::NodeId, u64, usize, usize, bool)>,
    last_raw_rel: (f32, f32, f32, f32),
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static PERSISTENT_MIRROR: std::cell::RefCell<Option<MirrorDom>> = const { std::cell::RefCell::new(None) };
}

#[cfg(target_arch = "wasm32")]
fn with_persistent_mirror<R>(
    doc: &web_sys::Document,
    f: impl FnOnce(&mut MirrorDom) -> R,
) -> Option<R> {
    use wasm_bindgen::JsCast;
    PERSISTENT_MIRROR.with(|cell| {
        let mut guard = cell.borrow_mut();
        let needs_init = guard.as_ref().is_none_or(|m| m.doc != *doc);
        if needs_init {
            let body = doc.body()?;
            let mirror: web_sys::HtmlElement = doc.create_element("div").ok()?.dyn_into().ok()?;
            let st = mirror.style();
            let _ = st.set_property("position", "fixed");
            let _ = st.set_property("visibility", "hidden");
            let _ = st.set_property("pointer-events", "none");
            let _ = st.set_property("left", "-99999px");
            let _ = st.set_property("top", "0px");
            let _ = st.set_property("box-sizing", "border-box");
            let _ = st.set_property("overflow-wrap", "break-word");
            let _ = st.set_property("border-style", "solid");
            let _ = st.set_property("border-color", "transparent");
            let before = doc.create_text_node("");
            let marker: web_sys::HtmlElement = doc.create_element("span").ok()?.dyn_into().ok()?;
            let after = doc.create_text_node("");
            let _ = mirror.append_child(&before);
            let _ = mirror.append_child(&marker);
            let _ = mirror.append_child(&after);
            let _ = body.append_child(&mirror);
            *guard = Some(MirrorDom {
                doc: doc.clone(),
                mirror,
                before,
                marker,
                after,
                last_metrics: None,
                last_text_key: None,
                last_raw_rel: (0.0, 0.0, 0.0, 0.0),
            });
        }
        guard.as_mut().map(f)
    })
}

#[cfg(target_arch = "wasm32")]
#[allow(clippy::too_many_arguments)]
pub(crate) fn measure_live_selection_rect(
    fields: &std::sync::Mutex<crate::rich::dom::RichFields>,
    root: &web_sys::Element,
    node: nativeview_abi::NodeId,
    el: &web_sys::Element,
    value: &str,
    range: (u32, u32),
    metrics: &PlainFieldMetrics,
    composing: bool,
    query_gen: u32,
) -> Option<TextSelectionRect> {
    let surface_r = root.get_bounding_client_rect();
    let field_r = el.get_bounding_client_rect();
    let surface_box = BoxRect::new(
        surface_r.left() as f32,
        surface_r.top() as f32,
        surface_r.width() as f32,
        surface_r.height() as f32,
    );
    let field_box = BoxRect::new(
        field_r.left() as f32,
        field_r.top() as f32,
        field_r.width() as f32,
        field_r.height() as f32,
    );

    let lo = value.floor_char_boundary((range.0.min(range.1) as usize).min(value.len()));
    let hi = value.floor_char_boundary((range.0.max(range.1) as usize).min(value.len()));
    let is_range = lo < hi;

    if let Some(rich) = crate::rich::events::lock(fields).get(node) {
        let content_left = field_box.x + metrics.pad_left + metrics.border_width;
        let raw = match rich.selection_client_rect(value, (lo, hi), composing, query_gen == 0, (metrics.line_height_px, content_left)) {
            Some(br) => BoxRect::new(
                br.x,
                br.y,
                if is_range { br.width } else { br.width.max(2.0) },
                br.height.max(metrics.line_height_px),
            ),
            None => BoxRect::new(
                field_box.x + metrics.pad_left + metrics.border_width,
                field_box.y + metrics.pad_top + metrics.border_width,
                2.0,
                metrics.line_height_px,
            ),
        };
        return Some(finalize_web_selection_rect(
            raw,
            field_box,
            surface_box,
            is_range,
            metrics.rtl,
            composing,
            query_gen,
        ));
    }

    // Plain `<input>` / `<textarea>`: measure via a persistent offscreen mirror styled strictly
    // from `NodeStore` metrics. Password values are bullet-masked so secrets never touch the DOM.
    let doc = el.owner_document()?;
    let masked_owned;
    let (display_text, d_lo, d_hi) = if metrics.secure {
        let (m, mlo, mhi) = mask_secure_value_and_bounds(value, lo, hi);
        masked_owned = m;
        (masked_owned.as_str(), mlo, mhi)
    } else {
        (value, lo, hi)
    };

    // Scrollbar-adjusted content width: `client_width + 2*border_width` matches the inner wrap
    // width when a vertical scrollbar eats part of a `<textarea>`.
    let client_w = el.client_width() as f32;
    let mirror_w = if client_w > 0.0 {
        (client_w + metrics.border_width * 2.0).max(1.0)
    } else {
        field_box.width.max(1.0)
    };
    let mirror_w_bits = mirror_w.to_bits();

    let text_hash = nativeview_abi::xxh64(display_text.as_bytes(), 0);
    let text_key = (node, text_hash, d_lo, d_hi, is_range);

    let (rel_x, rel_y, m_w, m_h) = with_persistent_mirror(&doc, |dom| {
        let style_dirty = dom
            .last_metrics
            .as_ref()
            .is_none_or(|(prev, w)| *w != mirror_w_bits || prev != metrics);
        if style_dirty {
            let st = dom.mirror.style();
            let _ = st.set_property("width", &format!("{mirror_w}px"));
            if metrics.font_family.is_empty() {
                let _ = st.remove_property("font-family");
            } else {
                let _ = st.set_property("font-family", &metrics.font_family);
            }
            let _ = st.set_property("font-size", &format!("{}px", metrics.font_size));
            let _ = st.set_property("font-weight", &format!("{}", metrics.font_weight));
            let _ = st.set_property("font-style", metrics.font_style);
            let _ = st.set_property("line-height", &format!("{}px", metrics.line_height_px));
            let _ = st.set_property("letter-spacing", &format!("{}px", metrics.letter_spacing));
            let _ = st.set_property("text-align", metrics.text_align);
            let _ = st.set_property("border-width", &format!("{}px", metrics.border_width));
            let _ = st.set_property(
                "white-space",
                if metrics.multiline { "pre-wrap" } else { "pre" },
            );
            let _ = st.set_property("direction", if metrics.rtl { "rtl" } else { "ltr" });
            let _ = st.set_property(
                "padding",
                &format!(
                    "{}px {}px {}px {}px",
                    metrics.pad_top, metrics.pad_right, metrics.pad_bottom, metrics.pad_left
                ),
            );
            dom.last_metrics = Some((metrics.clone(), mirror_w_bits));
            dom.last_text_key = None;
        }

        if dom.last_text_key != Some(text_key) {
            dom.before.set_data(&display_text[..d_lo]);
            if is_range {
                dom.marker.set_text_content(Some(&display_text[d_lo..d_hi]));
            } else {
                dom.marker.set_text_content(Some("\u{200B}"));
            }
            dom.after.set_data(&display_text[d_hi..]);
            let mr = dom.mirror.get_bounding_client_rect();
            let sr = dom.marker.get_bounding_client_rect();
            dom.last_raw_rel = (
                (sr.left() - mr.left()) as f32,
                (sr.top() - mr.top()) as f32,
                sr.width() as f32,
                sr.height() as f32,
            );
            dom.last_text_key = Some(text_key);
        }

        let (raw_rx, raw_ry, raw_w, raw_h) = dom.last_raw_rel;
        let scroll_x = el.scroll_left() as f32;
        let scroll_y = el.scroll_top() as f32;
        let mut ry = raw_ry - scroll_y;
        // Single-line `<input>` vertically centers its line box inside the inner content box.
        if !metrics.multiline {
            let inner_top = metrics.pad_top + metrics.border_width;
            let inner_h = (field_box.height - inner_top - metrics.pad_bottom - metrics.border_width)
                .max(0.0);
            let line_h = raw_h.max(metrics.line_height_px);
            if inner_h > line_h {
                ry = inner_top + (inner_h - line_h) * 0.5;
            }
        }
        (raw_rx - scroll_x, ry, raw_w, raw_h)
    })?;

    let raw = BoxRect::new(
        field_box.x + rel_x,
        field_box.y + rel_y,
        if is_range { m_w } else { 2.0 },
        m_h.max(metrics.line_height_px),
    );
    Some(finalize_web_selection_rect(
        raw,
        field_box,
        surface_box,
        is_range,
        metrics.rtl,
        composing,
        query_gen,
    ))
}

#[cfg(any(target_arch = "wasm32", test))]
/// Abstract read-only DOM subtree view shared by rich text extraction (`push_text`), forward
/// UTF-16 caret placement (`place_in_dom`), and reverse DOM-to-UTF-16 counting (`units_before`).
pub(crate) trait DomTextTree: Sized {
    type Node: Clone;
    fn same_node(a: &Self::Node, b: &Self::Node) -> bool;
    fn text_data(node: &Self::Node, out: &mut String) -> bool;
    fn text_utf16_len(node: &Self::Node) -> Option<u32>;
    fn text_ends_with_nl(node: &Self::Node) -> bool;
    fn is_br(node: &Self::Node) -> bool;
    fn is_filler_br(node: &Self::Node) -> bool;
    fn is_block(node: &Self::Node) -> bool;
    fn parent_and_index(node: &Self::Node) -> Option<(Self::Node, u32)>;
    fn for_each_child(node: &Self::Node, f: &mut impl FnMut(Self::Node) -> bool) -> bool;
}

#[cfg(any(target_arch = "wasm32", test))]
#[derive(Default)]
struct WalkState {
    has_any: bool,
    ends_with_nl: bool,
}

#[cfg(any(target_arch = "wasm32", test))]
enum WalkPiece<'a, N> {
    Text(&'a N),
    Br(&'a N),
    BlockBreak(&'a N),
}

#[cfg(any(target_arch = "wasm32", test))]
fn walk_dom_text<T: DomTextTree>(
    node: &T::Node,
    root: bool,
    state: &mut WalkState,
    visit: &mut impl FnMut(WalkPiece<'_, T::Node>) -> bool,
) -> bool {
    if let Some(len) = T::text_utf16_len(node) {
        if !visit(WalkPiece::Text(node)) {
            return false;
        }
        if len > 0 {
            state.has_any = true;
            state.ends_with_nl = T::text_ends_with_nl(node);
        }
        return true;
    }
    if T::is_br(node) {
        if !T::is_filler_br(node) {
            if !visit(WalkPiece::Br(node)) {
                return false;
            }
            state.has_any = true;
            state.ends_with_nl = true;
        }
        return true;
    }
    if !root && T::is_block(node) && state.has_any && !state.ends_with_nl {
        if !visit(WalkPiece::BlockBreak(node)) {
            return false;
        }
        state.has_any = true;
        state.ends_with_nl = true;
    }
    T::for_each_child(node, &mut |child| walk_dom_text::<T>(&child, false, state, visit))
}

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn extract_dom_text<T: DomTextTree>(root: &T::Node, out: &mut String) {
    let mut state = WalkState::default();
    let _ = walk_dom_text::<T>(root, true, &mut state, &mut |piece| {
        match piece {
            WalkPiece::Text(n) => {
                let _ = T::text_data(n, out);
            }
            WalkPiece::Br(_) | WalkPiece::BlockBreak(_) => out.push('\n'),
        }
        true
    });
}

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn place_utf16_in_dom<T: DomTextTree>(
    root: &T::Node,
    mut left: u32,
) -> Option<(T::Node, u32)> {
    let mut state = WalkState::default();
    let mut found = None;
    let _ = walk_dom_text::<T>(root, true, &mut state, &mut |piece| {
        match piece {
            WalkPiece::Text(n) => {
                let len = T::text_utf16_len(n).unwrap_or(0);
                if left <= len {
                    found = Some((n.clone(), left));
                    return false;
                }
                left -= len;
            }
            WalkPiece::Br(br) => {
                if left == 0 {
                    found = T::parent_and_index(br);
                    return false;
                }
                left -= 1;
                if left == 0 {
                    found = T::parent_and_index(br).map(|(p, ix)| (p, ix + 1));
                    return false;
                }
            }
            WalkPiece::BlockBreak(blk) => {
                if left == 0 {
                    found = T::parent_and_index(blk);
                    return false;
                }
                left -= 1;
                if left == 0 {
                    found = Some((blk.clone(), 0));
                    return false;
                }
            }
        }
        true
    });
    found
}

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn utf16_before_in_dom<T: DomTextTree>(
    root: &T::Node,
    target: &T::Node,
    offset: u32,
) -> u32 {
    fn step<T: DomTextTree>(
        node: &T::Node,
        root: bool,
        target: &T::Node,
        offset: u32,
        state: &mut WalkState,
        units: &mut u32,
    ) -> bool {
        let here = T::same_node(node, target);
        if let Some(len) = T::text_utf16_len(node) {
            if here {
                *units += offset.min(len);
                return true;
            }
            *units += len;
            if len > 0 {
                state.has_any = true;
                state.ends_with_nl = T::text_ends_with_nl(node);
            }
            return false;
        }
        if T::is_br(node) {
            if here { return true; }
            if !T::is_filler_br(node) {
                *units += 1;
                state.has_any = true;
                state.ends_with_nl = true;
            }
            return false;
        }
        if !root && T::is_block(node) && state.has_any && !state.ends_with_nl {
            *units += 1;
            state.has_any = true;
            state.ends_with_nl = true;
        }
        let mut ix = 0u32;
        let mut hit = false;
        let _ = T::for_each_child(node, &mut |child| {
            if here && ix == offset { hit = true; return false; }
            if step::<T>(&child, false, target, offset, state, units) { hit = true; return false; }
            ix += 1;
            true
        });
        hit || here
    }
    let mut state = WalkState::default();
    let mut units = 0u32;
    let _ = step::<T>(root, true, target, offset, &mut state, &mut units);
    units
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    #[test]
    fn mask_secure_value_replaces_every_scalar_without_leaking_secret() {
        let (masked, lo, hi) = mask_secure_value_and_bounds("s3cr€t!", 2, 7);
        assert!(!masked.contains('s') && !masked.contains('3') && !masked.contains('€'));
        assert_eq!(masked.chars().count(), 7);
        let unit = '•'.len_utf8();
        assert_eq!((lo, hi), (2 * unit, 5 * unit));
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum Kind { Text(String), Br { filler: bool }, Block, Inline }
    #[derive(Debug, PartialEq, Eq)]
    struct TestNode { id: usize, kind: Kind, children: Vec<Rc<TestNode>> }
    #[derive(Clone, Debug)]
    struct TestRef { node: Rc<TestNode>, parent: Option<(Box<TestRef>, u32)> }
    struct TestTree;
    impl DomTextTree for TestTree {
        type Node = TestRef;
        fn same_node(a: &Self::Node, b: &Self::Node) -> bool { Rc::ptr_eq(&a.node, &b.node) }
        fn text_data(n: &Self::Node, out: &mut String) -> bool {
            if let Kind::Text(s) = &n.node.kind { out.push_str(s); true } else { false }
        }
        fn text_utf16_len(n: &Self::Node) -> Option<u32> {
            match &n.node.kind { Kind::Text(s) => Some(s.encode_utf16().count() as u32), _ => None }
        }
        fn text_ends_with_nl(n: &Self::Node) -> bool {
            matches!(&n.node.kind, Kind::Text(s) if s.ends_with('\n'))
        }
        fn is_br(n: &Self::Node) -> bool { matches!(n.node.kind, Kind::Br { .. }) }
        fn is_filler_br(n: &Self::Node) -> bool { matches!(n.node.kind, Kind::Br { filler: true }) }
        fn is_block(n: &Self::Node) -> bool { matches!(n.node.kind, Kind::Block) }
        fn parent_and_index(n: &Self::Node) -> Option<(Self::Node, u32)> {
            n.parent.as_ref().map(|(p, ix)| ((**p).clone(), *ix))
        }
        fn for_each_child(n: &Self::Node, f: &mut impl FnMut(Self::Node) -> bool) -> bool {
            for (ix, c) in n.node.children.iter().enumerate() {
                let child = TestRef { node: Rc::clone(c), parent: Some((Box::new(n.clone()), ix as u32)) };
                if !f(child) { return false; }
            }
            true
        }
    }

    #[test]
    fn multiline_composed_dom_text_and_utf16_offsets_align_across_br_and_blocks() {
        let t = |id, s: &str| Rc::new(TestNode { id, kind: Kind::Text(s.into()), children: vec![] });
        let br = |id, filler| Rc::new(TestNode { id, kind: Kind::Br { filler }, children: vec![] });
        let blk = |id, children| Rc::new(TestNode { id, kind: Kind::Block, children });
        // `<div><span>hi😀</span><br>日</div><div>end<br data-nv-filler></div>`
        let span = Rc::new(TestNode { id: 10, kind: Kind::Inline, children: vec![t(11, "hi😀")] });
        let root = TestRef {
            node: blk(0, vec![
                blk(1, vec![span, br(2, false), t(3, "日")]),
                blk(4, vec![t(5, "end"), br(6, true)]),
            ]),
            parent: None,
        };
        let mut extracted = String::new();
        extract_dom_text::<TestTree>(&root, &mut extracted);
        assert_eq!(extracted, "hi😀\n日\nend");
        let total = extracted.encode_utf16().count() as u32;
        for u in 0..=total {
            let (node, off) = place_utf16_in_dom::<TestTree>(&root, u).expect("placed offset");
            let back = utf16_before_in_dom::<TestTree>(&root, &node, off);
            assert_eq!(back, u, "bidirectional DOM<->UTF-16 roundtrip failed at unit {u}");
        }
        let (n, off) = place_utf16_in_dom::<TestTree>(&root, 5).expect("after br");
        assert_eq!((n.node.id, off), (1, 2));
        let (n, off) = place_utf16_in_dom::<TestTree>(&root, 7).expect("start of block 4");
        assert_eq!((n.node.id, off), (4, 0));
    }

    #[test]
    fn finalize_web_selection_rect_sanitizes_infinite_and_nan_dimensions() {
        let field = BoxRect::new(10.0, 20.0, 200.0, 40.0);
        let surface = BoxRect::new(0.0, 0.0, 400.0, 300.0);
        let inf_raw = BoxRect::new(12.0, 22.0, f32::INFINITY, f32::INFINITY);
        let r = finalize_web_selection_rect(inf_raw, field, surface, false, false, false, 0);
        assert!(r.width.is_finite() && r.width == 2.0, "infinite width must sanitize to 2.0: {r:?}");
        assert!(r.height.is_finite() && r.height == 1.0, "infinite height must sanitize to 1.0: {r:?}");
    }
}
