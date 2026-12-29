//! Scroll and sticky/overlay-origin observation for [`super::ProjectionEngine`].

use nativeview_abi::NodeId;

use super::engine::{ProjectionEngine, NO_SLOT};
use super::observe::sanitize_xy;
use super::scale_correct::{matrix_of, then};

impl ProjectionEngine {
    /// Scroll offset of `id` (zero when it does not scroll).
    #[inline]
    pub(crate) fn offset_of(&self, id: NodeId) -> [f32; 2] {
        self.offsets
            .binary_search_by_key(&id.raw(), |(n, _)| n.raw())
            .map_or([0.0; 2], |i| self.offsets[i].1)
    }

    /// Recomputes `slot`'s scroll and sticky/overlay-origin sums; returns the viewport-space
    /// shift `(sticky_delta - scroll_delta)` to carry running flights by.
    pub(crate) fn refresh_scroll(&mut self, slot: u32) -> [f32; 2] {
        let Some(n) = self.node(slot) else {
            return [0.0; 2];
        };
        let (start, len, seg) = (n.anc_start as usize, n.anc_len as usize, n.seg_len as usize);
        // A scroller shifts content *before* its transform, so `a`'s linear 2x2 map scales `a`'s
        // scroll delta. A sticky / overlay-origin delta shifts `a` in `a`'s parent space (after
        // `a`'s own transform around its unshifted box), so only *outer* ancestors' transforms
        // scale `a`'s sticky/overlay delta.
        let (mut raw, mut viewport, mut local) = ([0.0; 2], [0.0; 2], [0.0; 2]);
        let (mut sticky_raw, mut sticky_vp, mut sticky_local) = ([0.0; 2], [0.0; 2], [0.0; 2]);
        for (i, &(a, [xx, yx, xy, yy], [stx, sty])) in self.anc[start..start + len].iter().enumerate() {
            let [dx, dy] = self.offset_of(a);
            raw[0] += dx;
            raw[1] += dy;
            sticky_raw[0] += stx;
            sticky_raw[1] += sty;
            let (x, y) = (viewport[0] + dx, viewport[1] + dy);
            let sticky_before_m = [sticky_vp[0] + stx, sticky_vp[1] + sty];
            let (sx_m, sy_m) = (
                xx * sticky_vp[0] + xy * sticky_vp[1],
                yx * sticky_vp[0] + yy * sticky_vp[1],
            );
            viewport = [xx * x + xy * y, yx * x + yy * y];
            sticky_vp = [sx_m + stx, sy_m + sty];
            if i + 1 == seg {
                local = if n.proj_parent == NO_SLOT { viewport } else { [x, y] };
                // When `a` is `proj_parent`, `a.rest`/`a.live` is centered on `a.layout + a.own_sticky`
                // so descendants enter `a` shifted by `sticky_before_m` (including `a`'s own sticky).
                sticky_local = if n.proj_parent == NO_SLOT { sticky_vp } else { sticky_before_m };
            }
        }
        let Some(n) = self.node_mut(slot) else { return [0.0; 2] };
        let scroll_delta = [viewport[0] - n.viewport_scroll[0], viewport[1] - n.viewport_scroll[1]];
        let sticky_delta = [sticky_vp[0] - n.anc_sticky[0], sticky_vp[1] - n.anc_sticky[1]];
        n.scroll_all = raw;
        n.viewport_scroll = viewport;
        n.scroll_seg = local;
        n.anc_sticky_raw = sticky_raw;
        n.anc_sticky = sticky_vp;
        n.anc_sticky_seg = sticky_local;
        [sticky_delta[0] - scroll_delta[0], sticky_delta[1] - scroll_delta[1]]
    }

    /// Records scroll container `id`'s offset and carries every flight below it by the delta
    /// (velocity untouched). Returns `true` when any pose moved.
    pub fn set_scroll_offset(&mut self, id: NodeId, x: f32, y: f32) -> bool {
        self.record_offset(id, [x, y]) && self.apply_scroll()
    }

    /// Like [`Self::set_scroll_offset`], also refreshing live sticky/overlay-origin offsets on
    /// tracked nodes and their ancestors so sticky clamping stays accurate during scroll-only
    /// updates.
    pub fn set_scroll_offset_with_offsets(
        &mut self,
        id: NodeId,
        x: f32,
        y: f32,
        offsets_of: impl Fn(NodeId) -> ([f32; 2], Option<[f32; 2]>),
    ) -> bool {
        let scroll_changed = self.record_offset(id, [x, y]);
        let c0 = self.changed.len();
        let mut moved = false;
        let mut needs_resolve = false;
        for i in 0..self.tracked.len() {
            let slot = self.tracked[i];
            let Some((nid, start, len, prev_own)) = self.node(slot).map(|n| {
                (n.id, n.anc_start as usize, n.anc_len as usize, n.overlay_delta.unwrap_or(n.own_sticky))
            }) else {
                continue;
            };
            let (raw_st, raw_ov) = offsets_of(nid);
            let next_st = sanitize_xy(raw_st);
            let next_ov = raw_ov.map(sanitize_xy);
            let next_own = next_ov.unwrap_or(next_st);
            let own_delta = [next_own[0] - prev_own[0], next_own[1] - prev_own[1]];
            let mut anc_changed = false;
            let end = (start + len).min(self.anc.len());
            for entry in &mut self.anc[start..end] {
                let (ast, aov) = offsets_of(entry.0);
                let next_d = aov.map(sanitize_xy).unwrap_or_else(|| sanitize_xy(ast));
                if entry.2 != next_d {
                    entry.2 = next_d;
                    anc_changed = true;
                }
            }
            if !scroll_changed && own_delta == [0.0; 2] && !anc_changed {
                continue;
            }
            let anc_shift = self.refresh_scroll(slot);
            if anc_shift == [0.0; 2] && own_delta == [0.0; 2] && !anc_changed {
                continue;
            }
            let rest_parent = self.parent_map(slot, false, false);
            let own_vp = if own_delta != [0.0; 2] {
                [
                    rest_parent[0] * own_delta[0] + rest_parent[2] * own_delta[1],
                    rest_parent[1] * own_delta[0] + rest_parent[3] * own_delta[1],
                ]
            } else {
                [0.0; 2]
            };
            let total = [anc_shift[0] + own_vp[0], anc_shift[1] + own_vp[1]];
            let eff = self.node(slot).and_then(|n| {
                n.layout.map(|r| nativeview_engine::LayoutRect {
                    x: r.x + next_own[0],
                    y: r.y + next_own[1],
                    width: r.width,
                    height: r.height,
                })
            });
            let Some(n) = self.node_mut(slot) else { continue };
            n.own_sticky = next_st;
            n.overlay_delta = next_ov;
            if let Some(eff) = eff {
                n.rest = then(&matrix_of(&n.base_tf, eff), &rest_parent);
            }
            if total != [0.0; 2] {
                moved = true;
                if let Some(f) = n.flight.as_mut() {
                    f.carry(total[0], total[1]);
                }
                if let Some(v) = n.view.as_mut() {
                    v.x += total[0];
                    v.y += total[1];
                }
            }
            needs_resolve = true;
        }
        if needs_resolve {
            self.resolve();
            moved |= self.changed.len() > c0;
        }
        moved
    }

    /// Stores `id`'s offset; returns whether it changed.
    pub(super) fn record_offset(&mut self, id: NodeId, v: [f32; 2]) -> bool {
        let v = v.map(|c| if c.is_finite() { c } else { 0.0 });
        match self.offsets.binary_search_by_key(&id.raw(), |(n, _)| n.raw()) {
            Ok(i) if self.offsets[i].1 == v => false,
            Ok(i) => {
                self.offsets[i].1 = v;
                true
            }
            Err(i) => {
                self.offsets.insert(i, (id, v));
                true
            }
        }
    }

    /// Replaces every scroll offset (sorted by node id, as `FrameTickHook::on_scroll` delivers
    /// them). Returns `true` when any pose moved.
    pub fn set_scroll_offsets(&mut self, offsets: impl Iterator<Item = (NodeId, [f32; 2])>) -> bool {
        let before = self.offsets.len();
        let mut same = true;
        let mut i = 0usize;
        for (id, v) in offsets {
            if i < before && self.offsets[i] == (id, v) {
                i += 1;
                continue;
            }
            same = false;
            if i < self.offsets.len() {
                self.offsets[i] = (id, v);
            } else {
                self.offsets.push((id, v));
            }
            i += 1;
        }
        if i != before {
            same = false;
            self.offsets.truncate(i);
        }
        if same || self.tracked.is_empty() {
            return false;
        }
        self.apply_scroll()
    }

    pub(super) fn apply_scroll(&mut self) -> bool {
        let mut moved = false;
        for i in 0..self.tracked.len() {
            let slot = self.tracked[i];
            let d = self.refresh_scroll(slot);
            if d == [0.0; 2] {
                continue;
            }
            moved = true;
            let Some(n) = self.node_mut(slot) else { continue };
            if let Some(f) = n.flight.as_mut() {
                f.carry(d[0], d[1]);
            }
            n.rest[4] += d[0];
            n.rest[5] += d[1];
            if let Some(v) = n.view.as_mut() {
                v.x += d[0];
                v.y += d[1];
            }
        }
        if moved {
            self.resolve();
        }
        moved
    }
}
