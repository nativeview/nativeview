//! Cached, zero-steady-state-allocation sub-rectangle resolution for `ScrollIntoViewController`
//! text byte-range reveals (honoring top-down inherited ancestor typography).

use nativeview_abi::Xxh64Hasher;
use nativeview_engine::LayoutRect;
use nativeview_layout::{
    CaretRect, HeuristicTextMeasurer, ResolvedTextStyle, TextLayout, TextMeasurer, TextStyle,
    resolve_inherited_text,
};
use nativeview_store::{MAX_TREE_DEPTH, NodeId, NodeStore};
use nativeview_tables::tables::TextContent;

/// Walks `target -> ... -> root` into `ancestors` and folds inherited `Typography` top-down
/// (`root -> ... -> target`) with zero heap allocations once `ancestors` is warmed.
pub(crate) fn resolve_ancestor_text_style(
    store: &NodeStore,
    target: NodeId,
    ancestors: &mut Vec<NodeId>,
) -> ResolvedTextStyle {
    ancestors.clear();
    let mut cur = Some(target);
    while let Some(id) = cur {
        if ancestors.len() >= MAX_TREE_DEPTH {
            break;
        }
        ancestors.push(id);
        cur = store.parent(id).filter(|&p| p != id);
    }
    let mut style = ResolvedTextStyle::default();
    for &id in ancestors.iter().rev() {
        style = resolve_inherited_text(store, id, style);
    }
    style
}

fn hash_text_style(style: &TextStyle<&str>) -> u64 {
    let mut h = Xxh64Hasher::new(0x5245_564C);
    h.update(style.font_family.as_bytes());
    h.update_u32(style.font_size.to_bits());
    h.update_u32(u32::from(style.font_weight));
    h.update_u32(style.font_style as u32);
    h.update_u32(style.line_height.0);
    h.update_u32(style.letter_spacing.to_bits());
    h.update_u32(style.white_space as u32);
    h.update_u32(style.text_wrap as u32);
    h.update_u32(style.word_break as u32);
    h.update_u32(style.overflow_wrap as u32);
    h.update_u32(style.text_align as u32);
    h.update_u32(style.text_transform as u32);
    h.update_u32(style.max_lines);
    h.digest()
}

/// Reusable layout + scratch cache held on `SurfaceScrollState` so repeated Find Next/Prev
/// navigations inside the same paragraph allocate 0 bytes and resolve in O(lines).
#[derive(Default)]
pub(crate) struct RangeRevealCache {
    cached: Option<(NodeId, u64, u64, u32, usize, u64, TextLayout)>,
    ancestors: Vec<NodeId>,
    boxes: Vec<CaretRect>,
}

impl RangeRevealCache {
    /// Resolves the node-local bounding rectangle of UTF-8 byte range `start..end` inside `target`
    /// at measured `content_width`, honoring top-down inherited ancestor typography and an optional
    /// real shaped [`TextMeasurer`] (falling back to [`HeuristicTextMeasurer`] only when `None`).
    pub(crate) fn resolve_text_range_rect(
        &mut self,
        store: &NodeStore,
        target: NodeId,
        content_width: f32,
        start: usize,
        end: usize,
        measurer: Option<&dyn TextMeasurer>,
    ) -> Option<LayoutRect> {
        let tc = store.try_row::<TextContent>(target)?;
        let text = tc.text();
        let (s, e) = (start.min(text.len()), end.min(text.len()));
        if s >= e || !text.is_char_boundary(s) || !text.is_char_boundary(e) {
            return None;
        }
        let resolved = resolve_ancestor_text_style(store, target, &mut self.ancestors);
        let style = resolved.in_store(store);
        let mut th = Xxh64Hasher::new(0x5458_5452);
        th.update(text.as_bytes());
        let text_hash = th.digest();
        let style_hash = hash_text_style(&style);
        let max_w = (content_width.is_finite() && content_width > 0.0).then_some(content_width);
        let width_bits = max_w.unwrap_or(0.0).to_bits();
        let meas_key = measurer.map_or(0usize, |m| {
            (m as *const dyn TextMeasurer as *const ()) as usize
        });
        let meas_epoch = measurer.map_or(0u64, TextMeasurer::font_epoch);

        let hit = matches!(
            self.cached.as_ref(),
            Some((id, th, sh, wb, mk, me, _))
                if *id == target && *th == text_hash && *sh == style_hash && *wb == width_bits && *mk == meas_key && *me == meas_epoch
        );
        if !hit {
            let layout =
                measurer
                    .unwrap_or(&HeuristicTextMeasurer)
                    .text_layout(text, &style, &[], max_w);
            let need = layout.lines.len().saturating_mul(2).max(16);
            if self.boxes.capacity() < need {
                self.boxes.reserve(need - self.boxes.len());
            }
            self.cached = Some((
                target, text_hash, style_hash, width_bits, meas_key, meas_epoch, layout,
            ));
        }
        let (_, _, _, _, _, _, layout) = self.cached.as_ref()?;
        layout.boxes_into(text, s..e, &mut self.boxes);
        let first = self.boxes.first()?;
        let (mut x0, mut y0, mut x1, mut y1) = (
            first.x,
            first.y,
            first.x + first.width,
            first.y + first.height,
        );
        for r in self.boxes.iter().skip(1) {
            x0 = x0.min(r.x);
            y0 = y0.min(r.y);
            x1 = x1.max(r.x + r.width);
            y1 = y1.max(r.y + r.height);
        }
        Some(LayoutRect {
            x: x0,
            y: y0,
            width: (x1 - x0).max(1.0),
            height: (y1 - y0).max(1.0),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_layout::{TextCluster, TextLine};
    use std::sync::atomic::{AtomicU64, Ordering};

    struct EpochMeasurer {
        epoch: AtomicU64,
    }
    impl TextMeasurer for EpochMeasurer {
        fn font_epoch(&self) -> u64 {
            self.epoch.load(Ordering::Relaxed)
        }
        fn measure(&self, _text: &str, _style: &TextStyle<&str>, _mw: Option<f32>) -> (f32, f32) {
            (100.0, 20.0)
        }
        fn text_layout(
            &self,
            text: &str,
            _style: &TextStyle<&str>,
            _: &[nativeview_layout::StyledRange],
            _mw: Option<f32>,
        ) -> TextLayout {
            let step = if self.font_epoch() == 0 { 10.0 } else { 25.0 };
            let mut tl = TextLayout::default();
            tl.lines.push(TextLine {
                start: 0,
                end: text.len(),
                y: 0.0,
                height: step,
                rtl: false,
                clusters: 0..text.len(),
            });
            for (i, ch) in text.char_indices() {
                tl.clusters.push(TextCluster {
                    start: i,
                    end: i + ch.len_utf8(),
                    x: i as f32 * step,
                    width: step,
                    rtl: false,
                });
            }
            tl
        }
    }

    #[test]
    fn range_reveal_cache_invalidates_on_font_epoch_bump() {
        nativeview_tables::tables::register_core_tables();
        let mut store = NodeStore::new();
        let node = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<TextContent>(n).text("abcdef");
            tx.commit_into(&mut nativeview_store::ChangeSet::default());
            n
        };
        let m = EpochMeasurer {
            epoch: AtomicU64::new(0),
        };
        let mut cache = RangeRevealCache::default();
        let r0 = cache
            .resolve_text_range_rect(&store, node, 200.0, 2, 4, Some(&m))
            .expect("r0");
        assert!((r0.x - 20.0).abs() < 1e-4 && (r0.height - 10.0).abs() < 1e-4);
        m.epoch.store(1, Ordering::Relaxed);
        let r1 = cache
            .resolve_text_range_rect(&store, node, 200.0, 2, 4, Some(&m))
            .expect("r1");
        assert!(
            (r1.x - 50.0).abs() < 1e-4 && (r1.height - 25.0).abs() < 1e-4,
            "font_epoch bump must invalidate cache: {r1:?}"
        );
    }
}
