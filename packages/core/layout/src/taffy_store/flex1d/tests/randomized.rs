//! Seeded randomized differential parity fuzzing (2,600 trees, zero panics, zero skips).

use std::sync::Arc;

use nativeview_engine::Viewport;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    AlignContent, AlignItems, AlignSelf, BoxSizing, ContainerType, Direction, Display,
    FlexDirection, FlexWrap, JustifyContent, Layout, Overflow, Position, TextContent, Typography,
    Visual, core_realization_order,
};

use crate::TextMeasurer;

use super::{Rng, WrappingTextMeasurer, assert_parity};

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

fn rand_overflow(rng: &mut Rng) -> Overflow {
    match rng.range(3) {
        0 => Overflow::Visible,
        1 => Overflow::Hidden,
        _ => Overflow::Scroll,
    }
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
            let mut v = tx.edit::<Visual>(NodeId::ROOT);
            if rng.chance(1, 2) {
                v = v.border_width((rng.range(6) as f32) * 1.0);
            }
            if rng.chance(1, 3) {
                let _ = v
                    .overflow_x(rand_overflow(rng))
                    .overflow_y(rand_overflow(rng));
            }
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
                        rng.f32_range(0.1, 3.0)
                    })
                    .flex_shrink(match rng.range(4) {
                        0 => 0.0,
                        1 => 1.0,
                        2 => 0.25,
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

                if rng.chance(1, 6) {
                    l = l
                        .position(Position::Relative)
                        .inset_left(rand_len(rng, true, true, true))
                        .inset_right(rand_len(rng, true, true, true))
                        .inset_top(rand_len(rng, true, true, true))
                        .inset_bottom(rand_len(rng, true, true, true));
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
                if rng.chance(1, 3) {
                    let _ = v
                        .overflow_x(rand_overflow(rng))
                        .overflow_y(rand_overflow(rng));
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
    let mut total_hits = 0u64;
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
        total_hits += assert_parity(
            &store,
            &changes,
            vp,
            capture_edges,
            true,
            Arc::clone(&measurer),
            &format!("pure_flex1d seed={seed}"),
        );
    }
    assert!(total_hits >= 2_000);
}

#[test]
fn differential_parity_600_mixed_fallback_trees() {
    let measurer: Arc<dyn TextMeasurer> = Arc::new(WrappingTextMeasurer);
    let mut total_hits = 0u64;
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
        total_hits += assert_parity(
            &store,
            &changes,
            vp,
            capture_edges,
            false,
            Arc::clone(&measurer),
            &format!("mixed_fallback seed={seed}"),
        );
    }
    assert!(
        total_hits >= 400,
        "mixed fallback trees must still exercise SIMPLE_FLEX_1D heavily (hits={total_hits})"
    );
}
