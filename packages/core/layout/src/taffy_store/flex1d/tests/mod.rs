//! Shared differential parity harness comparing `SIMPLE_FLEX_1D` against pure Taffy 0.17.0.

mod adversarial;
mod definiteness;
mod randomized;

use std::sync::Arc;

use nativeview_engine::Viewport;
use nativeview_store::{ChangeSet, NodeId, NodeStore};

use crate::{SizeConstraints, SurfaceMeasure, TaffyStoreLayout, TextMeasurer, TextStyle};

/// Deterministic SplitMix64 PRNG (zero external crate deps, reproducible across platforms).
pub(super) struct Rng(u64);

impl Rng {
    pub(super) fn new(seed: u64) -> Self {
        Self(seed.wrapping_add(0x9E37_79B9_7F4A_7C15))
    }

    pub(super) fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub(super) fn range(&mut self, upper: usize) -> usize {
        (self.next_u64() as usize) % upper
    }

    pub(super) fn chance(&mut self, num: usize, den: usize) -> bool {
        self.range(den) < num
    }

    pub(super) fn f32_range(&mut self, lo: f32, hi: f32) -> f32 {
        let u = (self.next_u64() >> 40) as f32 / ((1u32 << 24) as f32);
        lo + u * (hi - lo)
    }
}

/// Deterministic wrapping text measurer (width wraps into multiple lines when `max_width` is set).
pub(super) struct WrappingTextMeasurer;

impl TextMeasurer for WrappingTextMeasurer {
    fn measure(&self, text: &str, style: &TextStyle<&str>, max_width: Option<f32>) -> (f32, f32) {
        let char_w = (style.font_size * 0.55).max(4.0);
        let line_h = style.line_height_points().unwrap_or(style.font_size * 1.25);
        let chars = text.chars().count().max(1) as f32;
        let single_w = chars * char_w;
        match max_width {
            Some(limit) if limit > 0.0 && single_w > limit => {
                let per_line = (limit / char_w).floor().max(1.0);
                let lines = (chars / per_line).ceil().max(1.0);
                (per_line * char_w, lines * line_h)
            }
            Some(limit) if limit <= 0.0 => (char_w, chars * line_h),
            _ => (single_w, line_h),
        }
    }
}

pub(super) fn assert_f32_close(a: f32, b: f32, label: &str) {
    if a.is_nan() && b.is_nan() {
        return;
    }
    let diff = (a - b).abs();
    assert!(
        diff <= 1e-5,
        "{label}: float mismatch fast={a} ref={b} diff={diff}"
    );
}

pub(super) fn assert_surface_measure_parity(a: SurfaceMeasure, b: SurfaceMeasure, label: &str) {
    assert_f32_close(a.width, b.width, &format!("{label}.width"));
    assert_f32_close(a.height, b.height, &format!("{label}.height"));
    assert_f32_close(
        a.first_baseline,
        b.first_baseline,
        &format!("{label}.first_baseline"),
    );
    assert_f32_close(
        a.last_baseline,
        b.last_baseline,
        &format!("{label}.last_baseline"),
    );
}

pub(super) fn assert_engines_match(
    store: &NodeStore,
    fast: &TaffyStoreLayout,
    reference: &TaffyStoreLayout,
    capture_edges: bool,
    label: &str,
) {
    assert_eq!(
        reference.flex1d_hits, 0,
        "{label}: reference Taffy must never execute SIMPLE_FLEX_1D"
    );
    for idx in 0..store.capacity() {
        let Some(id) = store.id_at(idx) else {
            continue;
        };
        let rf = fast.layout_of(id);
        let rr = reference.layout_of(id);
        assert_eq!(
            rf, rr,
            "{label}: rounded LayoutRect mismatch for {id:?}: fast={rf:?} ref={rr:?}"
        );

        let bf = fast.boxes[idx];
        let br = reference.boxes[idx];
        for (axis, a, b) in [
            ("x", bf.x, br.x),
            ("y", bf.y, br.y),
            ("w", bf.w, br.w),
            ("h", bf.h, br.h),
        ] {
            assert_f32_close(a, b, &format!("{label}: unrounded box.{axis} {id:?}"));
        }

        if capture_edges {
            let ef = fast.box_edges_of(id);
            let er = reference.box_edges_of(id);
            match (ef, er) {
                (Some(a), Some(b)) => {
                    for i in 0..4 {
                        assert_f32_close(
                            a.margin[i],
                            b.margin[i],
                            &format!("{label}: margin[{i}] {id:?}"),
                        );
                        assert_f32_close(
                            a.border[i],
                            b.border[i],
                            &format!("{label}: border[{i}] {id:?}"),
                        );
                        assert_f32_close(
                            a.padding[i],
                            b.padding[i],
                            &format!("{label}: padding[{i}] {id:?}"),
                        );
                    }
                    assert_f32_close(a.content_w, b.content_w, &format!("{label}: content_w {id:?}"));
                    assert_f32_close(a.content_h, b.content_h, &format!("{label}: content_h {id:?}"));
                }
                (None, None) => {}
                _ => panic!("{label}: box_edges presence mismatch for {id:?}: fast={ef:?} ref={er:?}"),
            }
        }
    }
}

/// Runs `fast` (`SIMPLE_FLEX_1D` enabled) and `reference` (pure Taffy 0.17.0) on `store`,
/// asserting exact parity with zero panics. Returns `fast.flex1d_hits`.
pub(super) fn assert_parity(
    store: &NodeStore,
    changes: &ChangeSet,
    vp: Viewport,
    capture_edges: bool,
    require_fast_hit: bool,
    measurer: Arc<dyn TextMeasurer>,
    label: &str,
) -> u64 {
    let mut fast = TaffyStoreLayout::new();
    let mut reference = TaffyStoreLayout::new();
    reference.force_taffy_flexbox = true;

    fast.set_text_measurer(Arc::clone(&measurer));
    reference.set_text_measurer(measurer);
    if capture_edges {
        fast.set_capture_box_edges(true);
        reference.set_capture_box_edges(true);
    }

    fast.sync_changes(store, changes);
    reference.sync_changes(store, changes);
    assert!(fast.compute_layout(store, NodeId::ROOT, vp));
    assert!(reference.compute_layout(store, NodeId::ROOT, vp));

    if require_fast_hit {
        assert!(
            fast.flex1d_hits > 0,
            "{label}: expected SIMPLE_FLEX_1D to execute (flex1d_hits == 0)"
        );
    }
    assert_engines_match(store, &fast, &reference, capture_edges, label);
    fast.flex1d_hits
}

pub(super) fn assert_measure_root_parity(
    store: &NodeStore,
    fast: &mut TaffyStoreLayout,
    reference: &mut TaffyStoreLayout,
    constraints: SizeConstraints,
    label: &str,
) {
    for ideal in [false, true] {
        let hits_before = fast.flex1d_hits;
        let mf = fast.measure_root(store, NodeId::ROOT, constraints, ideal);
        let mr = reference.measure_root(store, NodeId::ROOT, constraints, ideal);
        assert!(
            fast.flex1d_hits > hits_before,
            "{label} ideal={ideal}: dry-run measure_root must hit SIMPLE_FLEX_1D"
        );
        assert_eq!(
            reference.flex1d_hits, 0,
            "{label} ideal={ideal}: reference dry-run measure_root must bypass SIMPLE_FLEX_1D"
        );
        assert_surface_measure_parity(mf, mr, &format!("{label} ideal={ideal}"));
    }
}
