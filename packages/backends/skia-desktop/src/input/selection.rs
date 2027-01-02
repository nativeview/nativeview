//! Host-level canvas text drag-to-select, multi-click (word/paragraph), keyboard extension
//! (`Shift+Arrow*`, `Shift+Home/End`, `Cmd/Ctrl+A`, `Cmd/Ctrl+C`, `Escape`), and clipboard
//! copy via [`nativeview_engine::TextExchange`] for [`DesktopSession`], honoring
//! `Typography::user_select` (`None` / `All` / `Text`).

use nativeview_engine::LayoutRect;
use nativeview_layout::{
    CaretRect, SelectionHandleGeometry, SelectionMoveUnit, TextHighlightSpan, TextLayout,
    TextMeasurer, clamp_char_boundary, hit_test_selection_handle, resolve_inherited_text,
    step_selection_offset, update_selection_highlight,
};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{DebugId, TextContent, Typography, UserSelect};

use crate::DesktopApp;
use crate::session::{DesktopSession, now_us};

#[derive(Debug, Clone)]
pub(crate) struct SelectableSceneTextNode {
    pub(crate) node_id: NodeId,
    pub(crate) text: String,
    pub(crate) rect: LayoutRect,
    pub(crate) user_select: UserSelect,
    pub(crate) dark_scheme: bool,
}

impl SelectableSceneTextNode {
    #[inline]
    fn is_selectable(&self) -> bool {
        matches!(self.user_select, UserSelect::Text | UserSelect::All)
    }
}

/// Pure multi-node canvas selection state for [`DesktopSession`] using generation-safe `NodeId`
/// endpoints so rebuilding or scoping the node list never shifts indices onto unrelated nodes.
#[derive(Debug, Default)]
pub(crate) struct SceneTextSelectionState {
    nodes: Vec<SelectableSceneTextNode>,
    anchor: Option<(NodeId, usize)>,
    focus: Option<(NodeId, usize)>,
    dragging: bool,
    touch_handles: bool,
    handle_drag: bool,
    handle_offset: (f32, f32),
    active_handles: [Option<(NodeId, LayoutRect, SelectionHandleGeometry)>; 2],
    last_highlighted: Vec<NodeId>,
    next_highlighted: Vec<NodeId>,
    spans_scratch: Vec<TextHighlightSpan>,
    walk_stack_scratch: Vec<NodeId>,
    rects_scratch: Vec<CaretRect>,
    layout_cache: Vec<(NodeId, u64, u32, TextLayout)>,
    scope_root: Option<NodeId>,
    click_count: u8,
    last_press_us: u64,
    last_press_pos: (f32, f32),
    last_press_node: Option<NodeId>,
}

impl SceneTextSelectionState {
    #[inline]
    fn index_of(&self, id: NodeId) -> Option<usize> {
        self.nodes.iter().position(|n| n.node_id == id)
    }

    #[inline]
    pub(crate) fn is_active(&self) -> bool {
        self.ordered().is_some()
    }

    #[inline]
    pub(crate) fn is_dragging(&self) -> bool {
        self.dragging
    }

    pub(crate) fn clear(&mut self) -> bool {
        let had = self.anchor.is_some() || self.focus.is_some();
        self.anchor = None;
        self.focus = None;
        self.dragging = false;
        self.handle_drag = false;
        self.handle_offset = (0.0, 0.0);
        self.touch_handles = false;
        self.active_handles = [None, None];
        self.click_count = 0;
        had
    }

    fn ordered(&self) -> Option<((usize, usize), (usize, usize))> {
        let (aid, ao) = self.anchor?;
        let (fid, fo) = self.focus?;
        let ai = self.index_of(aid)?;
        let fi = self.index_of(fid)?;
        if ai == fi && ao == fo {
            return None;
        }
        Some(if (ai, ao) <= (fi, fo) { ((ai, ao), (fi, fo)) } else { ((fi, fo), (ai, ao)) })
    }

    pub(crate) fn selected_text(&self) -> String {
        let Some(((sn, so), (en, eo))) = self.ordered() else {
            return String::new();
        };
        let mut out = String::new();
        let mut wrote = false;
        for i in sn..=en {
            let Some(n) = self.nodes.get(i) else { break };
            if !n.is_selectable() {
                continue;
            }
            let s = if i == sn { clamp_char_boundary(&n.text, so) } else { 0 };
            let e = if i == en { clamp_char_boundary(&n.text, eo) } else { n.text.len() };
            if s > e {
                continue;
            }
            if wrote {
                out.push('\n');
            }
            out.push_str(&n.text[s..e]);
            wrote = true;
        }
        out
    }
}

fn effective_text_selection_mode(store: &NodeStore, id: NodeId) -> UserSelect {
    let mut cur = Some(id);
    while let Some(nid) = cur {
        if let Some(t) = store.try_row::<Typography>(nid)
            && t.is_user_select_explicit()
        {
            return t.user_select();
        }
        cur = store.parent(nid);
    }
    UserSelect::Auto
}

fn word_bounds(s: &str, off: usize) -> (usize, usize) {
    nativeview_engine::editing::word_bounds_at(s, off)
}

fn enclosing_selection_area_root(store: &NodeStore, id: NodeId) -> NodeId {
    let mut cur = Some(id);
    while let Some(nid) = cur {
        if let Some(dbg) = store.try_row::<DebugId>(nid)
            && dbg.slot() == "selection-area"
        {
            return nid;
        }
        cur = store.parent(nid);
    }
    NodeId::ROOT
}

fn text_layout_key_hash(text: &str, style: &nativeview_layout::TextStyle<&str>) -> u64 {
    let mut h = nativeview_abi::Xxh64Hasher::new(0x5345_4C4C);
    h.update(text.as_bytes());
    h.update_u32(style.font_size.to_bits());
    h.update_u32(u32::from(style.font_weight));
    h.update_u32(style.font_style as u32);
    h.update_u32(style.line_height.0);
    h.update_u32(style.letter_spacing.to_bits());
    h.update_u32(style.white_space as u32);
    h.update_u32(style.text_align as u32);
    h.update_u32(style.text_wrap as u32);
    h.update_u32(style.max_lines);
    h.update(style.font_family.as_bytes());
    h.digest()
}

impl<A: DesktopApp> DesktopSession<A> {
    fn collect_scene_text_nodes(&mut self, scope_root: Option<NodeId>, include_nested_areas: bool) {
        let store = self.replica.store();
        let backend = self.replica.backend();
        let root = scope_root
            .filter(|&id| store.is_live(id))
            .unwrap_or(NodeId::ROOT);
        let mut stack = std::mem::take(&mut self.canvas_selection.walk_stack_scratch);
        stack.clear();
        stack.push(root);
        let mut count = 0usize;
        while let Some(id) = stack.pop() {
            if let Some(tc) = store.try_row::<TextContent>(id)
                && !tc.text().is_empty()
                && let Some(rect) = backend
                    .visual_rect_of(store, id)
                    .or_else(|| backend.layout_tree().layout_of(id))
            {
                let us = effective_text_selection_mode(store, id);
                if let Some(slot) = self.canvas_selection.nodes.get_mut(count) {
                    slot.node_id = id;
                    if slot.text != tc.text() {
                        slot.text.clear();
                        slot.text.push_str(tc.text());
                    }
                    slot.rect = rect;
                    slot.user_select = us;
                    slot.dark_scheme = false;
                } else {
                    self.canvas_selection.nodes.push(SelectableSceneTextNode {
                        node_id: id,
                        text: tc.text().to_owned(),
                        rect,
                        user_select: us,
                        dark_scheme: false,
                    });
                }
                count += 1;
            }
            for &child in store.children(id).iter().rev() {
                if !include_nested_areas
                    && child != root
                    && store.try_row::<DebugId>(child).is_some_and(|dbg| dbg.slot() == "selection-area")
                {
                    continue;
                }
                stack.push(child);
            }
        }
        self.canvas_selection.nodes.truncate(count);
        self.canvas_selection.walk_stack_scratch = stack;
    }

    fn cached_node_layout(&mut self, node_idx: usize) -> Option<&TextLayout> {
        let (nid, width) = {
            let n = self.canvas_selection.nodes.get(node_idx)?;
            (n.node_id, n.rect.width)
        };
        let store = self.replica.store();
        let resolved = resolve_inherited_text(store, nid, Default::default());
        let style = resolved.in_store(store);
        let text = &self.canvas_selection.nodes[node_idx].text;
        let hash = text_layout_key_hash(text, &style);
        let wbits = width.to_bits();
        if let Some(pos) = self.canvas_selection.layout_cache.iter().position(|e| e.0 == nid) {
            if self.canvas_selection.layout_cache[pos].1 == hash
                && self.canvas_selection.layout_cache[pos].2 == wbits
            {
                return Some(&self.canvas_selection.layout_cache[pos].3);
            }
            let tl = self.replica.backend().text_engine().text_layout(text, &style, &[], (width > 0.0).then_some(width));
            self.canvas_selection.layout_cache[pos] = (nid, hash, wbits, tl);
            return Some(&self.canvas_selection.layout_cache[pos].3);
        }
        let tl = self.replica.backend().text_engine().text_layout(text, &style, &[], (width > 0.0).then_some(width));
        if self.canvas_selection.layout_cache.len() >= 64 {
            self.canvas_selection.layout_cache.remove(0);
        }
        self.canvas_selection.layout_cache.push((nid, hash, wbits, tl));
        self.canvas_selection.layout_cache.last().map(|e| &e.3)
    }

    fn hit_scene_text_offset(&mut self, x: f32, y: f32) -> Option<(usize, usize)> {
        let hit_i = self.canvas_selection.nodes.iter().enumerate().rev().find_map(|(i, n)| {
            let r = n.rect;
            (x >= r.x && x <= r.x + r.width && y >= r.y && y <= r.y + r.height).then_some(i)
        })?;
        let r = self.canvas_selection.nodes[hit_i].rect;
        let lx = (x - r.x).max(0.0);
        let ly = (y - r.y).max(0.0);
        let _ = self.cached_node_layout(hit_i)?;
        let n = &self.canvas_selection.nodes[hit_i];
        let tl = &self.canvas_selection.layout_cache.iter().find(|e| e.0 == n.node_id)?.3;
        let hit = tl.hit(&n.text, lx, ly);
        Some((hit_i, clamp_char_boundary(&n.text, hit.byte_offset)))
    }

    /// Returns the currently selected non-editable canvas text, if any.
    pub fn scene_selected_text(&self) -> String {
        self.canvas_selection.selected_text()
    }

    /// Publishes active canvas selection highlights into `replica`'s `TextHighlight` table so
    /// the Skia paragraph painter renders live selection rectangles and touch handles.
    fn sync_scene_selection_highlights(&mut self) {
        let ordered = self.canvas_selection.ordered();
        let show_handles = self.canvas_selection.touch_handles;
        let (first_sel, last_sel) = if let Some(((sn, _), (en, _))) = ordered {
            let first = (sn..=en).find(|&i| self.canvas_selection.nodes.get(i).is_some_and(SelectableSceneTextNode::is_selectable));
            let last = (sn..=en).rev().find(|&i| self.canvas_selection.nodes.get(i).is_some_and(SelectableSceneTextNode::is_selectable));
            (first, last)
        } else {
            (None, None)
        };

        self.canvas_selection.active_handles = [None, None];
        let mut next_highlighted = std::mem::take(&mut self.canvas_selection.next_highlighted);
        next_highlighted.clear();
        let mut last_highlighted = std::mem::take(&mut self.canvas_selection.last_highlighted);
        let mut rects_scratch = std::mem::take(&mut self.canvas_selection.rects_scratch);

        if let Some(((sn, so), (en, eo))) = ordered {
            for (slot_i, target_idx, is_start) in [(0usize, first_sel, true), (1usize, last_sel, false)] {
                if show_handles
                    && let Some(idx) = target_idx
                    && self.cached_node_layout(idx).is_some()
                    && let Some(n) = self.canvas_selection.nodes.get(idx)
                {
                    let s = if idx == sn { clamp_char_boundary(&n.text, so) } else { 0 };
                    let e = if idx == en { clamp_char_boundary(&n.text, eo) } else { n.text.len() };
                    if s < e
                        && let Some(entry) = self.canvas_selection.layout_cache.iter().find(|c| c.0 == n.node_id)
                    {
                        let (sh, eh) = entry.3.selection_geometry_into(&n.text, s..e, is_start, !is_start, &mut rects_scratch);
                        if let Some(h) = if is_start { sh } else { eh } {
                            self.canvas_selection.active_handles[slot_i] = Some((n.node_id, n.rect, h));
                        }
                    }
                }
            }
        }

        if let Some(((sn, _), (en, _))) = ordered {
            let store = self.replica.store();
            let scene = self.replica.backend().layout_tree().scene();
            for i in sn..=en {
                if let Some(n) = self.canvas_selection.nodes.get_mut(i)
                    && n.is_selectable()
                    && store.is_live(n.node_id)
                {
                    n.dark_scheme = scene.is_dark_color_scheme(store, n.node_id);
                }
            }
        }
        let nodes = &self.canvas_selection.nodes;
        let mut spans_scratch = std::mem::take(&mut self.canvas_selection.spans_scratch);
        let _ = self.replica.edit_and_commit(|tx| {
            if let Some(((sn, so), (en, eo))) = ordered {
                for i in sn..=en {
                    let Some(n) = nodes.get(i) else { break };
                    if !n.is_selectable() || !tx.store().is_live(n.node_id) { continue; }
                    let s = if i == sn { clamp_char_boundary(&n.text, so) } else { 0 };
                    let e = if i == en { clamp_char_boundary(&n.text, eo) } else { n.text.len() };
                    if s >= e { continue; }
                    let span = TextHighlightSpan::selection(
                        s as u32,
                        e as u32,
                        show_handles && first_sel == Some(i),
                        show_handles && last_sel == Some(i),
                        n.dark_scheme,
                    );
                    update_selection_highlight(tx, n.node_id, Some(span), &mut spans_scratch);
                    next_highlighted.push(n.node_id);
                }
            }
            for old_id in last_highlighted.drain(..) {
                if !next_highlighted.contains(&old_id) && tx.store().is_live(old_id) {
                    update_selection_highlight(tx, old_id, None, &mut spans_scratch);
                }
            }
        });
        std::mem::swap(&mut last_highlighted, &mut next_highlighted);
        self.canvas_selection.last_highlighted = last_highlighted;
        self.canvas_selection.next_highlighted = next_highlighted;
        self.canvas_selection.spans_scratch = spans_scratch;
        self.canvas_selection.rects_scratch = rects_scratch;
    }

    pub(crate) fn scene_selection_pointer_down(
        &mut self,
        x: f32,
        y: f32,
        is_touch: bool,
        shift_extend: bool,
    ) -> bool {
        // Retain active SelectionArea scope when checking touch handles first.
        let active_scope = self.canvas_selection.scope_root;
        self.collect_scene_text_nodes(active_scope, false);
        if (is_touch || self.canvas_selection.touch_handles)
            && let Some(((sn, so), (en, eo))) = self.canvas_selection.ordered()
        {
            let start_ep = (self.canvas_selection.nodes[sn].node_id, so);
            let end_ep = (self.canvas_selection.nodes[en].node_id, eo);
            for (slot_i, is_start) in [(0usize, true), (1usize, false)] {
                if let Some((_, rect, h)) = self.canvas_selection.active_handles[slot_i]
                    && hit_test_selection_handle(&h, x - rect.x, y - rect.y)
                {
                    self.canvas_selection.anchor = Some(if is_start { end_ep } else { start_ep });
                    self.canvas_selection.focus = Some(if is_start { start_ep } else { end_ep });
                    self.canvas_selection.dragging = true;
                    self.canvas_selection.handle_drag = true;
                    self.canvas_selection.touch_handles = true;
                    self.canvas_selection.handle_offset = (
                        x - (rect.x + h.x),
                        y - (rect.y + (h.top_y + h.bottom_y) * 0.5),
                    );
                    self.sync_scene_selection_highlights();
                    return true;
                }
            }
        }
        self.collect_scene_text_nodes(None, true);
        let Some((raw_idx, off)) = self.hit_scene_text_offset(x, y) else {
            let cleared = self.canvas_selection.clear();
            if cleared { self.sync_scene_selection_highlights(); }
            return cleared;
        };
        let hit_id = self.canvas_selection.nodes[raw_idx].node_id;
        let area_root = enclosing_selection_area_root(self.replica.store(), hit_id);
        let scope_changed = self.canvas_selection.scope_root != Some(area_root);
        self.canvas_selection.scope_root = Some(area_root);
        self.collect_scene_text_nodes(Some(area_root), false);
        let Some(idx) = self.canvas_selection.nodes.iter().position(|n| n.node_id == hit_id) else {
            return false;
        };
        let n = &self.canvas_selection.nodes[idx];
        if !n.is_selectable() {
            let cleared = self.canvas_selection.clear();
            if cleared { self.sync_scene_selection_highlights(); }
            return cleared;
        }
        let ts = now_us();
        if shift_extend && !scope_changed
            && let Some((anc_id, _)) = self.canvas_selection.anchor
            && let Some(an) = self.canvas_selection.index_of(anc_id)
        {
            self.canvas_selection.touch_handles = is_touch;
            self.canvas_selection.dragging = true;
            self.canvas_selection.handle_drag = false;
            self.canvas_selection.handle_offset = (0.0, 0.0);
            let next_off = if n.user_select == UserSelect::All {
                if idx < an { 0 } else { n.text.len() }
            } else {
                off
            };
            self.canvas_selection.focus = Some((hit_id, next_off));
            self.sync_scene_selection_highlights();
            return true;
        }
        let consec = ts.saturating_sub(self.canvas_selection.last_press_us) <= 450_000
            && (x - self.canvas_selection.last_press_pos.0).abs() <= 6.0
            && (y - self.canvas_selection.last_press_pos.1).abs() <= 6.0
            && self.canvas_selection.last_press_node == Some(hit_id);
        let clicks = if consec {
            self.canvas_selection.click_count.saturating_add(1).min(3)
        } else {
            1
        };
        self.canvas_selection.click_count = clicks;
        self.canvas_selection.last_press_us = ts;
        self.canvas_selection.last_press_pos = (x, y);
        self.canvas_selection.last_press_node = Some(hit_id);
        self.canvas_selection.touch_handles = is_touch;
        self.canvas_selection.dragging = true;
        self.canvas_selection.handle_drag = false;
        self.canvas_selection.handle_offset = (0.0, 0.0);
        if n.user_select == UserSelect::All || clicks >= 3 {
            self.canvas_selection.anchor = Some((hit_id, 0));
            self.canvas_selection.focus = Some((hit_id, n.text.len()));
        } else if clicks == 2 {
            let (ws, we) = word_bounds(&n.text, off);
            self.canvas_selection.anchor = Some((hit_id, ws));
            self.canvas_selection.focus = Some((hit_id, we));
        } else {
            self.canvas_selection.anchor = Some((hit_id, off));
            self.canvas_selection.focus = Some((hit_id, off));
        }
        self.sync_scene_selection_highlights();
        true
    }

    pub(crate) fn scene_selection_pointer_move(&mut self, x: f32, y: f32) -> bool {
        if !self.canvas_selection.is_dragging() {
            return false;
        }
        let (ax, ay) = if self.canvas_selection.handle_drag {
            (x - self.canvas_selection.handle_offset.0, y - self.canvas_selection.handle_offset.1)
        } else {
            (x, y)
        };
        let Some((idx, off)) = self.hit_scene_text_offset(ax, ay) else {
            return false;
        };
        let Some(n) = self.canvas_selection.nodes.get(idx) else {
            return false;
        };
        if !n.is_selectable() {
            return false;
        }
        let nid = n.node_id;
        let next_off = if n.user_select == UserSelect::All {
            let an = self.canvas_selection.anchor.and_then(|(aid, _)| self.canvas_selection.index_of(aid));
            if an.is_some_and(|a| idx < a) { 0 } else { n.text.len() }
        } else {
            off
        };
        let next = Some((nid, next_off));
        if self.canvas_selection.focus == next {
            return false;
        }
        self.canvas_selection.focus = next;
        self.sync_scene_selection_highlights();
        true
    }

    pub(crate) fn scene_selection_pointer_up(&mut self) {
        self.canvas_selection.dragging = false;
        self.canvas_selection.handle_drag = false;
        self.canvas_selection.handle_offset = (0.0, 0.0);
    }

    pub(crate) fn handle_scene_selection_key(
        &mut self,
        key: &str,
        meta: bool,
        ctrl: bool,
        shift: bool,
        alt: bool,
    ) -> bool {
        let primary = meta || ctrl;
        if primary && matches!(key, "a" | "A") {
            let scope = self.canvas_selection.scope_root;
            self.collect_scene_text_nodes(scope, false);
            let first = self.canvas_selection.nodes.iter().position(SelectableSceneTextNode::is_selectable);
            let last = self.canvas_selection.nodes.iter().rposition(SelectableSceneTextNode::is_selectable);
            if let (Some(f), Some(l)) = (first, last) {
                let fid = self.canvas_selection.nodes[f].node_id;
                let lid = self.canvas_selection.nodes[l].node_id;
                let llen = self.canvas_selection.nodes[l].text.len();
                self.canvas_selection.anchor = Some((fid, 0));
                self.canvas_selection.focus = Some((lid, llen));
                self.sync_scene_selection_highlights();
                return true;
            }
            return false;
        }
        if primary && matches!(key, "c" | "C") && self.canvas_selection.is_active() {
            let text = self.canvas_selection.selected_text();
            if !text.is_empty() {
                let _ = self.text_exchange.set_text(&text);
                return true;
            }
        }
        if key == nativeview_abi::CLOSE_KEY_ESCAPE && self.canvas_selection.is_active() {
            let cleared = self.canvas_selection.clear();
            if cleared { self.sync_scene_selection_highlights(); }
            return cleared;
        }
        if shift
            && let Some((fid, foff)) = self.canvas_selection.focus.or(self.canvas_selection.anchor)
            && let Some(fi) = self.canvas_selection.index_of(fid)
        {
            let Some(n) = self.canvas_selection.nodes.get(fi) else { return false };
            let unit = if meta {
                SelectionMoveUnit::LineBoundary
            } else if alt || ctrl {
                SelectionMoveUnit::Word
            } else {
                SelectionMoveUnit::Grapheme
            };
            let next: Option<(NodeId, usize)> = match key {
                "ArrowLeft" => {
                    if foff == 0 {
                        (0..fi)
                            .rev()
                            .find(|&i| self.canvas_selection.nodes[i].is_selectable())
                            .map(|i| (self.canvas_selection.nodes[i].node_id, self.canvas_selection.nodes[i].text.len()))
                    } else {
                        Some((fid, step_selection_offset(&n.text, Option::<&TextLayout>::None, foff, -1, unit)))
                    }
                }
                "ArrowRight" => {
                    if foff >= n.text.len() {
                        (fi + 1..self.canvas_selection.nodes.len())
                            .find(|&i| self.canvas_selection.nodes[i].is_selectable())
                            .map(|i| (self.canvas_selection.nodes[i].node_id, 0))
                    } else {
                        Some((fid, step_selection_offset(&n.text, Option::<&TextLayout>::None, foff, 1, unit)))
                    }
                }
                "ArrowUp" => {
                    if foff > 0 {
                        Some((fid, 0))
                    } else {
                        (0..fi)
                            .rev()
                            .find(|&i| self.canvas_selection.nodes[i].is_selectable())
                            .map(|i| (self.canvas_selection.nodes[i].node_id, self.canvas_selection.nodes[i].text.len()))
                    }
                }
                "ArrowDown" => {
                    if foff < n.text.len() {
                        Some((fid, n.text.len()))
                    } else {
                        (fi + 1..self.canvas_selection.nodes.len())
                            .find(|&i| self.canvas_selection.nodes[i].is_selectable())
                            .map(|i| (self.canvas_selection.nodes[i].node_id, 0))
                    }
                }
                "Home" => Some((fid, 0)),
                "End" => Some((fid, n.text.len())),
                _ => None,
            };
            if let Some(target) = next {
                self.canvas_selection.focus = Some(target);
                self.sync_scene_selection_highlights();
                return true;
            }
        }
        false
    }
}
