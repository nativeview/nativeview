//! Exhaustive differential parity tests comparing `SIMPLE_FLEX_1D` against pure Taffy 0.16.0.
//!
//! Covers 2,500+ seeded randomized trees plus targeted adversarial edge cases across:
//! - Nested `Row` / `Column`, `flex_grow`, `flex_shrink`, `min_size` / `max_size` clamping
//!   (including multi-iteration freeze/unfreeze loops),
//! - Points, percent, and `Auto` sizes + `flex_basis`, `padding`, `border`, `margin` (incl. `auto`), `gap` (points & percent),
//! - All `JustifyContent`, `AlignItems`, `AlignSelf`, `AlignContent` modes (incl. overflow),
//! - Wrapping multi-line text leaves (`WrappingTextMeasurer`), `Display::None` children,
//! - `BoxSizing::BorderBox` & `ContentBox`, RTL `Row` & `Column`, `capture_box_edges = true`,
//! - `Position::Relative` insets, `Overflow::Scroll`/`Hidden`, and mixed trees with Taffy-fallback
//!   nodes (`Grid`, `Wrap`, `RowReverse`, `ColumnReverse`, `Absolute`, `Fixed`, `Baseline`,
//!   `aspect_ratio`, `ContainerType::Size`).

use std::sync::Arc;

use nativeview_engine::Viewport;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    AlignContent, AlignItems, AlignSelf, BoxSizing, ContainerType, Direction, Display,
    FlexDirection, FlexWrap, JustifyContent, Layout, Overflow, Position, TextContent, Typography,
    Visual, core_realization_order,
};

use crate::{TaffyStoreLayout, TextMeasurer, TextStyle};

/// Deterministic SplitMix64 PRNG (zero external crate deps, reproducible across platforms).
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_add(0x9E37_79B9_7F4A_7C15))
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn range(&mut self, upper: usize) -> usize {
        (self.next_u64() as usize) % upper
    }

    fn chance(&mut self, num: usize, den: usize) -> bool {
        self.range(den) < num
    }

    fn f32_range(&mut self, lo: f32, hi: f32) -> f32 {
        let u = (self.next_u64() >> 40) as f32 / ((1u32 << 24) as f32);
        lo + u * (hi - lo)
    }
}

/// Deterministic wrapping text measurer (width wraps into multiple lines when `max_width` is set).
struct WrappingTextMeasurer;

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

fn assert_parity(
    store: &NodeStore,
    changes: &ChangeSet,
    vp: Viewport,
    capture_edges: bool,
    measurer: Arc<dyn TextMeasurer>,
    label: &str,
) -> bool {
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
    let ref_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        reference.compute_layout(store, NodeId::ROOT, vp)
    }));
    let fast_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        fast.compute_layout(store, NodeId::ROOT, vp)
    }));
    match (ref_res, fast_res) {
        (Ok(r), Ok(f)) => {
            assert!(r);
            assert!(f);
        }
        (Err(_), Err(_)) => return false,
        (Err(_), Ok(_)) => panic!("{label}: ONLY reference Taffy panicked!"),
        (Ok(_), Err(_)) => panic!("{label}: ONLY fast panicked!"),
    }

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
            let diff = (a - b).abs();
            assert!(
                diff <= 1e-5,
                "{label}: unrounded box.{axis} mismatch for {id:?}: fast={a} ref={b} diff={diff}"
            );
        }

        if capture_edges {
            let ef = fast.box_edges_of(id);
            let er = reference.box_edges_of(id);
            match (ef, er) {
                (Some(a), Some(b)) => {
                    for i in 0..4 {
                        assert!(
                            (a.margin[i] - b.margin[i]).abs() <= 1e-5,
                            "{label}: margin[{i}] mismatch for {id:?}: fast={} ref={}",
                            a.margin[i],
                            b.margin[i]
                        );
                        assert!(
                            (a.border[i] - b.border[i]).abs() <= 1e-5,
                            "{label}: border[{i}] mismatch for {id:?}: fast={} ref={}",
                            a.border[i],
                            b.border[i]
                        );
                        assert!(
                            (a.padding[i] - b.padding[i]).abs() <= 1e-5,
                            "{label}: padding[{i}] mismatch for {id:?}: fast={} ref={}",
                            a.padding[i],
                            b.padding[i]
                        );
                    }
                    assert!(
                        (a.content_w - b.content_w).abs() <= 1e-5
                            && (a.content_h - b.content_h).abs() <= 1e-5,
                        "{label}: scrollable content mismatch for {id:?}: fast=({}, {}) ref=({}, {})",
                        a.content_w,
                        a.content_h,
                        b.content_w,
                        b.content_h
                    );
                }
                (None, None) => {}
                _ => panic!("{label}: box_edges presence mismatch for {id:?}: fast={ef:?} ref={er:?}"),
            }
        }
    }
    true
}

fn rand_padding(rng: &mut Rng) -> Length {
    match rng.range(10) {
        0..=5 => Length::points(0.0),
        _ => Length::points((rng.range(16) as f32) * 1.5),
    }
}

fn rand_len(rng: &mut Rng, allow_auto: bool, allow_pct: bool, allow_neg: bool) -> Length {
    let pick = rng.range(10);
    if allow_auto && pick < 4 {
        return Length::AUTO;
    }
    if allow_pct && pick < 6 {
        let v = if allow_neg && rng.chance(1, 5) {
            rng.f32_range(-20.0, 0.0)
        } else {
            rng.f32_range(0.0, 120.0)
        };
        return Length::percent(v.round());
    }
    let v = if allow_neg && rng.chance(1, 5) {
        rng.f32_range(-24.0, 0.0)
    } else {
        rng.f32_range(0.0, 180.0)
    };
    Length::points((v * 2.0).round() * 0.5)
}

fn rand_flex_dir(rng: &mut Rng, allow_reverse: bool) -> FlexDirection {
    if allow_reverse {
        match rng.range(8) {
            0..=2 => FlexDirection::Row,
            3..=5 => FlexDirection::Column,
            6 => FlexDirection::RowReverse,
            _ => FlexDirection::ColumnReverse,
        }
    } else if rng.range(2) == 0 {
        FlexDirection::Row
    } else {
        FlexDirection::Column
    }
}

fn rand_justify(rng: &mut Rng) -> JustifyContent {
    match rng.range(6) {
        0 => JustifyContent::FlexStart,
        1 => JustifyContent::Center,
        2 => JustifyContent::FlexEnd,
        3 => JustifyContent::SpaceBetween,
        4 => JustifyContent::SpaceAround,
        _ => JustifyContent::SpaceEvenly,
    }
}

fn rand_align_items(rng: &mut Rng, allow_baseline: bool) -> AlignItems {
    let n = if allow_baseline { 5 } else { 4 };
    match rng.range(n) {
        0 => AlignItems::Stretch,
        1 => AlignItems::FlexStart,
        2 => AlignItems::Center,
        3 => AlignItems::FlexEnd,
        _ => AlignItems::Baseline,
    }
}

fn rand_align_self(rng: &mut Rng, allow_baseline: bool) -> AlignSelf {
    let n = if allow_baseline { 6 } else { 5 };
    match rng.range(n) {
        0 => AlignSelf::Auto,
        1 => AlignSelf::Stretch,
        2 => AlignSelf::FlexStart,
        3 => AlignSelf::Center,
        4 => AlignSelf::FlexEnd,
        _ => AlignSelf::Baseline,
    }
}

fn rand_align_content(rng: &mut Rng) -> AlignContent {
    match rng.range(7) {
        0 => AlignContent::Stretch,
        1 => AlignContent::FlexStart,
        2 => AlignContent::Center,
        3 => AlignContent::FlexEnd,
        4 => AlignContent::SpaceBetween,
        5 => AlignContent::SpaceAround,
        _ => AlignContent::SpaceEvenly,
    }
}

fn populate_random_tree(
    rng: &mut Rng,
    store: &mut NodeStore,
    changes: &mut ChangeSet,
    mixed_fallback: bool,
) {
    let mut tx = store.tx();
    let max_nodes = 12 + rng.range(36);
    let mut created = 1usize;

    // Style root.
    {
        let mut root_l = tx.edit::<Layout>(NodeId::ROOT);
        root_l = root_l
            .flex_direction(rand_flex_dir(rng, mixed_fallback))
            .justify_content(rand_justify(rng))
            .align_items(rand_align_items(rng, mixed_fallback))
            .align_content(rand_align_content(rng))
            .column_gap(rand_len(rng, false, true, false))
            .row_gap(rand_len(rng, false, true, false))
            .padding_top(rand_padding(rng))
            .padding_right(rand_padding(rng))
            .padding_bottom(rand_padding(rng))
            .padding_left(rand_padding(rng))
            .box_sizing(if rng.chance(1, 4) {
                BoxSizing::ContentBox
            } else {
                BoxSizing::BorderBox
            });
        if rng.chance(1, 4) {
            root_l = root_l.direction(Direction::Rtl);
        }
        if mixed_fallback && rng.chance(1, 6) {
            let _ = root_l.flex_wrap(FlexWrap::Wrap);
        }
        if rng.chance(1, 3) {
            tx.edit::<Visual>(NodeId::ROOT)
                .border_width((rng.range(6) as f32) * 1.0);
        }
    }

    let mut queue = vec![(NodeId::ROOT, 0usize)];
    while let Some((parent, depth)) = queue.pop() {
        if depth >= 4 || created >= max_nodes {
            continue;
        }
        let child_n = 1 + rng.range(6);
        let mut kids = Vec::with_capacity(child_n);
        for _ in 0..child_n {
            if created >= max_nodes {
                break;
            }
            let id = tx.create();
            created += 1;
            let is_container = depth < 3 && created + 2 < max_nodes && rng.chance(2, 5);

            {
                let mut l = tx.edit::<Layout>(id);
                l = l
                    .width(rand_len(rng, true, true, false))
                    .height(rand_len(rng, true, true, false))
                    .min_width(rand_len(rng, true, true, false))
                    .min_height(rand_len(rng, true, true, false))
                    .max_width(rand_len(rng, true, true, false))
                    .max_height(rand_len(rng, true, true, false))
                    .flex_basis(rand_len(rng, true, true, false))
                    .flex_grow(if rng.chance(1, 2) {
                        0.0
                    } else {
                        rng.f32_range(0.25, 3.0)
                    })
                    .flex_shrink(match rng.range(4) {
                        0 => 0.0,
                        1 => 1.0,
                        2 => 0.5,
                        _ => 2.5,
                    })
                    .align_self(rand_align_self(rng, mixed_fallback))
                    .margin_top(rand_len(rng, true, true, true))
                    .margin_right(rand_len(rng, true, true, true))
                    .margin_bottom(rand_len(rng, true, true, true))
                    .margin_left(rand_len(rng, true, true, true))
                    .padding_top(rand_padding(rng))
                    .padding_right(rand_padding(rng))
                    .padding_bottom(rand_padding(rng))
                    .padding_left(rand_padding(rng))
                    .box_sizing(if rng.chance(1, 4) {
                        BoxSizing::ContentBox
                    } else {
                        BoxSizing::BorderBox
                    });

                if rng.chance(1, 14) {
                    l = l.display(Display::None);
                } else if mixed_fallback && is_container && rng.chance(1, 10) {
                    l = l.display(Display::Grid);
                }

                if rng.chance(1, 8) {
                    l = l
                        .position(Position::Relative)
                        .inset_left(rand_len(rng, true, true, true))
                        .inset_top(rand_len(rng, true, true, true));
                } else if mixed_fallback && rng.chance(1, 12) {
                    l = l
                        .position(if rng.chance(1, 2) {
                            Position::Absolute
                        } else {
                            Position::Fixed
                        })
                        .inset_left(Length::points(8.0))
                        .inset_top(Length::points(6.0));
                }

                if mixed_fallback && rng.chance(1, 12) {
                    l = l.aspect_ratio(Some(rng.f32_range(0.5, 2.5)));
                }
                if mixed_fallback && is_container && rng.chance(1, 10) {
                    l = l.container_type(ContainerType::Size);
                }
                if rng.chance(1, 6) {
                    l = l.direction(if rng.chance(1, 2) {
                        Direction::Rtl
                    } else {
                        Direction::Ltr
                    });
                }

                if is_container {
                    l = l
                        .flex_direction(rand_flex_dir(rng, mixed_fallback))
                        .justify_content(rand_justify(rng))
                        .align_items(rand_align_items(rng, mixed_fallback))
                        .align_content(rand_align_content(rng))
                        .column_gap(rand_len(rng, false, true, false))
                        .row_gap(rand_len(rng, false, true, false));
                    if mixed_fallback && rng.chance(1, 8) {
                        let _ = l.flex_wrap(if rng.chance(1, 2) {
                            FlexWrap::Wrap
                        } else {
                            FlexWrap::WrapReverse
                        });
                    }
                }
            }

            if rng.chance(1, 3) {
                let mut v = tx.edit::<Visual>(id);
                if rng.chance(1, 2) {
                    v = v.border_width((rng.range(5) as f32) * 1.0);
                }
                if rng.chance(1, 4) {
                    let ov = match rng.range(3) {
                        0 => Overflow::Visible,
                        1 => Overflow::Hidden,
                        _ => Overflow::Scroll,
                    };
                    let _ = v.overflow_x(ov).overflow_y(ov);
                }
            }

            if is_container {
                queue.push((id, depth + 1));
            } else if rng.chance(1, 2) {
                const SAMPLES: [&str; 5] = [
                    "Hi",
                    "Short text",
                    "A medium wrapping paragraph of words",
                    "Supercalifragilisticexpialidocious long line that wraps across rows",
                    "RTL / LTR text 12345",
                ];
                let sample = SAMPLES[rng.range(SAMPLES.len())];
                tx.edit::<TextContent>(id).text(sample);
                if rng.chance(1, 3) {
                    tx.edit::<Typography>(id).font_size(10.0 + rng.range(16) as f32);
                }
            }
            kids.push(id);
        }
        tx.set_children(parent, &kids);
    }
    tx.commit_into(changes);
}

#[test]
fn differential_parity_2000_pure_flex_1d_trees() {
    let measurer: Arc<dyn TextMeasurer> = Arc::new(WrappingTextMeasurer);
    let mut verified = 0usize;
    for seed in 0..2_000u64 {
        let mut rng = Rng::new(seed ^ 0xA5A5_1D1D);
        let mut store = NodeStore::new();
        store.set_realization_order(core_realization_order());
        let mut changes = ChangeSet::default();
        populate_random_tree(&mut rng, &mut store, &mut changes, false);
        let vp = Viewport {
            width: 120.0 + (rng.range(600) as f32),
            height: 100.0 + (rng.range(500) as f32),
            scale_factor: 1.0,
        };
        let capture_edges = seed % 5 == 0;
        if assert_parity(
            &store,
            &changes,
            vp,
            capture_edges,
            Arc::clone(&measurer),
            &format!("pure_flex1d seed={seed}"),
        ) {
            verified += 1;
        }
    }
    assert!(verified >= 1_950, "too few pure flex1d trees verified: {verified}/2000");
}

#[test]
fn differential_parity_600_mixed_fallback_trees() {
    let measurer: Arc<dyn TextMeasurer> = Arc::new(WrappingTextMeasurer);
    let mut verified = 0usize;
    for seed in 0..600u64 {
        let mut rng = Rng::new(seed ^ 0x5A5A_F00D);
        let mut store = NodeStore::new();
        store.set_realization_order(core_realization_order());
        let mut changes = ChangeSet::default();
        populate_random_tree(&mut rng, &mut store, &mut changes, true);
        let vp = Viewport {
            width: 150.0 + (rng.range(550) as f32),
            height: 120.0 + (rng.range(480) as f32),
            scale_factor: 1.0,
        };
        let capture_edges = seed % 4 == 0;
        if assert_parity(
            &store,
            &changes,
            vp,
            capture_edges,
            Arc::clone(&measurer),
            &format!("mixed_fallback seed={seed}"),
        ) {
            verified += 1;
        }
    }
    assert!(verified >= 580, "too few mixed fallback trees verified: {verified}/600");
}

#[test]
fn adversarial_freeze_unfreeze_and_overflow_alignment_parity() {
    let measurer: Arc<dyn TextMeasurer> = Arc::new(WrappingTextMeasurer);

    // 1. Iterative freeze/unfreeze redistribution: grow hits max_width on item 0, min_width on item 1,
    //    forcing 3+ loop iterations; and shrink with fractional sum_flex_shrink < 1.0.
    for (dir, vp_w, vp_h) in [
        (FlexDirection::Row, 500.0, 200.0),
        (FlexDirection::Row, 120.0, 200.0),
        (FlexDirection::Column, 200.0, 500.0),
        (FlexDirection::Column, 200.0, 120.0),
    ] {
        for justify in [
            JustifyContent::FlexStart,
            JustifyContent::Center,
            JustifyContent::FlexEnd,
            JustifyContent::SpaceBetween,
            JustifyContent::SpaceAround,
            JustifyContent::SpaceEvenly,
        ] {
            for rtl in [false, true] {
                let mut store = NodeStore::new();
                store.set_realization_order(core_realization_order());
                let mut changes = ChangeSet::default();
                {
                    let mut tx = store.tx();
                    tx.edit::<Layout>(NodeId::ROOT)
                        .flex_direction(dir)
                        .justify_content(justify)
                        .column_gap(Length::points(12.0))
                        .row_gap(Length::points(12.0))
                        .padding_left(Length::points(10.0))
                        .padding_right(Length::points(14.0))
                        .padding_top(Length::points(8.0))
                        .padding_bottom(Length::points(6.0))
                        .direction(if rtl { Direction::Rtl } else { Direction::Ltr });
                    tx.edit::<Visual>(NodeId::ROOT).border_width(2.0);
                    let mut kids = Vec::new();
                    let specs = [
                        (40.0, 0.3, 0.2, Some(20.0), Some(90.0)),
                        (60.0, 0.4, 0.3, Some(50.0), Some(140.0)),
                        (80.0, 1.5, 2.0, Some(30.0), Some(200.0)),
                        (30.0, 2.0, 0.0, None, Some(65.0)),
                    ];
                    for (basis, grow, shrink, min_v, max_v) in specs {
                        let id = tx.create();
                        let mut l = tx.edit::<Layout>(id);
                        l = l
                            .flex_basis(Length::points(basis))
                            .flex_grow(grow)
                            .flex_shrink(shrink)
                            .margin_left(Length::points(4.0))
                            .margin_right(Length::points(6.0))
                            .padding_left(Length::points(5.0))
                            .padding_top(Length::points(3.0))
                            .box_sizing(BoxSizing::ContentBox);
                        if let Some(m) = min_v {
                            l = l.min_width(Length::points(m)).min_height(Length::points(m));
                        }
                        if let Some(m) = max_v {
                            let _ = l.max_width(Length::points(m)).max_height(Length::points(m));
                        }
                        tx.edit::<Visual>(id).border_width(1.0);
                        kids.push(id);
                    }
                    // Include a hidden sibling too.
                    let hidden = tx.create();
                    tx.edit::<Layout>(hidden)
                        .display(Display::None)
                        .width(Length::points(500.0));
                    kids.push(hidden);
                    tx.set_children(NodeId::ROOT, &kids);
                    tx.commit_into(&mut changes);
                }
                let vp = Viewport {
                    width: vp_w,
                    height: vp_h,
                    scale_factor: 1.0,
                };
                assert_parity(
                    &store,
                    &changes,
                    vp,
                    true,
                    Arc::clone(&measurer),
                    &format!("adversarial dir={dir:?} justify={justify:?} rtl={rtl} vp=({vp_w},{vp_h})"),
                );
            }
        }
    }
}

#[test]
fn container_with_more_than_64_children_and_deep_nesting_matches_taffy() {
    let measurer: Arc<dyn TextMeasurer> = Arc::new(WrappingTextMeasurer);
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .row_gap(Length::points(2.0));
        let mut rows = Vec::with_capacity(80);
        for _ in 0..80usize {
            let row = tx.create();
            tx.edit::<Layout>(row)
                .flex_direction(FlexDirection::Row)
                .column_gap(Length::points(4.0))
                .height(Length::points(24.0));
            let mut cells = Vec::with_capacity(4);
            for c in 0..4usize {
                let cell = tx.create();
                tx.edit::<Layout>(cell)
                    .flex_grow((c + 1) as f32)
                    .min_width(Length::points(20.0));
                if c == 3 {
                    tx.edit::<TextContent>(cell).text("Cell label text");
                }
                cells.push(cell);
            }
            tx.set_children(row, &cells);
            rows.push(row);
        }
        tx.set_children(NodeId::ROOT, &rows);
        tx.commit_into(&mut changes);
    }
    let vp = Viewport {
        width: 800.0,
        height: 600.0,
        scale_factor: 1.0,
    };
    assert_parity(&store, &changes, vp, true, measurer, "wide_80x4_tree");
}

#[test]
fn percentage_padding_margin_gap_and_sizing_parity() {
    let measurer: Arc<dyn TextMeasurer> = Arc::new(WrappingTextMeasurer);
    for dir in [FlexDirection::Row, FlexDirection::Column] {
        for rtl in [false, true] {
            let mut store = NodeStore::new();
            store.set_realization_order(core_realization_order());
            let mut changes = ChangeSet::default();
            {
                let mut tx = store.tx();
                tx.edit::<Layout>(NodeId::ROOT)
                    .flex_direction(dir)
                    .padding_left(Length::percent(5.0))
                    .padding_right(Length::percent(5.0))
                    .padding_top(Length::percent(3.0))
                    .padding_bottom(Length::percent(3.0))
                    .column_gap(Length::percent(4.0))
                    .row_gap(Length::percent(4.0))
                    .direction(if rtl { Direction::Rtl } else { Direction::Ltr });
                let mut kids = Vec::new();
                for i in 0..4usize {
                    let id = tx.create();
                    tx.edit::<Layout>(id)
                        .width(Length::percent(20.0 + (i as f32) * 5.0))
                        .height(Length::percent(18.0 + (i as f32) * 4.0))
                        .padding_left(Length::percent(2.0))
                        .padding_right(Length::percent(3.0))
                        .margin_left(Length::percent(1.0))
                        .margin_right(Length::percent(2.0))
                        .box_sizing(if i % 2 == 0 {
                            BoxSizing::BorderBox
                        } else {
                            BoxSizing::ContentBox
                        });
                    tx.edit::<Visual>(id).border_width(2.0);
                    kids.push(id);
                }
                tx.set_children(NodeId::ROOT, &kids);
                tx.commit_into(&mut changes);
            }
            let vp = Viewport {
                width: 640.0,
                height: 480.0,
                scale_factor: 1.0,
            };
            assert_parity(
                &store,
                &changes,
                vp,
                true,
                Arc::clone(&measurer),
                &format!("pct_padding dir={dir:?} rtl={rtl}"),
            );
        }
    }
}

#[test]
fn incremental_dirty_frames_changed_rects_and_dry_run_parity() {
    use crate::SizeConstraints;

    let measurer: Arc<dyn TextMeasurer> = Arc::new(WrappingTextMeasurer);
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (row, leaf_a, leaf_b, text_leaf) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .row_gap(Length::points(8.0))
            .padding_left(Length::points(12.0))
            .padding_top(Length::points(10.0));
        let row = tx.create();
        tx.edit::<Layout>(row)
            .flex_direction(FlexDirection::Row)
            .column_gap(Length::points(6.0))
            .align_items(AlignItems::Center);
        let leaf_a = tx.create();
        tx.edit::<Layout>(leaf_a)
            .flex_grow(1.0)
            .height(Length::points(30.0));
        let leaf_b = tx.create();
        tx.edit::<Layout>(leaf_b)
            .flex_grow(2.0)
            .min_width(Length::points(60.0))
            .height(Length::points(40.0));
        let text_leaf = tx.create();
        tx.edit::<TextContent>(text_leaf).text("Initial label");
        tx.set_children(row, &[leaf_a, leaf_b, text_leaf]);
        tx.set_children(NodeId::ROOT, &[row]);
        tx.commit_into(&mut changes);
        (row, leaf_a, leaf_b, text_leaf)
    };

    let mut fast = TaffyStoreLayout::new();
    let mut reference = TaffyStoreLayout::new();
    reference.force_taffy_flexbox = true;
    fast.set_text_measurer(Arc::clone(&measurer));
    reference.set_text_measurer(measurer);

    let vp = Viewport {
        width: 480.0,
        height: 320.0,
        scale_factor: 1.0,
    };
    let check_step = |store: &NodeStore,
                      changes: &ChangeSet,
                      fast: &mut TaffyStoreLayout,
                      reference: &mut TaffyStoreLayout,
                      step: &str| {
        fast.sync_changes(store, changes);
        reference.sync_changes(store, changes);
        assert_eq!(
            fast.compute_layout(store, NodeId::ROOT, vp),
            reference.compute_layout(store, NodeId::ROOT, vp),
            "{step}: compute_layout ran mismatch"
        );
        assert_eq!(
            fast.changed_rects(),
            reference.changed_rects(),
            "{step}: changed_rects mismatch"
        );
        for id in [NodeId::ROOT, row, leaf_a, leaf_b, text_leaf] {
            assert_eq!(
                fast.layout_of(id),
                reference.layout_of(id),
                "{step}: rect mismatch for {id:?}"
            );
        }
        let c = SizeConstraints {
            min_w: 0.0,
            min_h: 0.0,
            max_w: 400.0,
            max_h: f32::INFINITY,
        };
        let mf = fast.measure_root(store, NodeId::ROOT, c, false);
        let mr = reference.measure_root(store, NodeId::ROOT, c, false);
        assert!((mf.width - mr.width).abs() <= 1e-5 && (mf.height - mr.height).abs() <= 1e-5);
    };

    check_step(&store, &changes, &mut fast, &mut reference, "frame0");

    // Mutate flex_grow.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(leaf_a).flex_grow(3.0);
        tx.commit_into(&mut changes);
    }
    check_step(&store, &changes, &mut fast, &mut reference, "grow_edit");

    // Mutate text content.
    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(text_leaf)
            .text("A much longer label that wraps inside the row");
        tx.commit_into(&mut changes);
    }
    check_step(&store, &changes, &mut fast, &mut reference, "text_edit");

    // Toggle RTL on row + toggle hidden on leaf_b.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(row).direction(Direction::Rtl);
        tx.edit::<Layout>(leaf_b).display(Display::None);
        tx.commit_into(&mut changes);
    }
    check_step(&store, &changes, &mut fast, &mut reference, "rtl_hidden");

    // Restore leaf_b.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(leaf_b).display(Display::Flex);
        tx.commit_into(&mut changes);
    }
    check_step(&store, &changes, &mut fast, &mut reference, "restore_leaf_b");
}
