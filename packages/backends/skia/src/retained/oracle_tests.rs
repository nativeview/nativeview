//! Seeded random mutation oracle tests proving exact pixel-for-pixel equivalence between
//! incremental [`CompositorScene`] replay and a fresh [`SkiaBackend::rebuild_display_list`] on
//! both pure-Rust software rasterization and CPU Skia (`--features skia`), plus inherited
//! typography stop-pruning, arena compaction memory bounds, and `scroll_into_view` verification.

use nve_abi::ColorRgba;
use nve_components::paint::{BackgroundFill, GradientStop};
use nve_components::tables::{
    parse_box_shadow, BackgroundFillRes, BoxShadows, Display, FlexDirection, Layout, Overflow,
    Position, Scroll, TextContent, TextInput, Transform, Typography, Visibility, Visual,
};
use nve_engine::{StoreBackend, Viewport};
use nve_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};

use super::SceneDirtyKind;
use crate::raster::{rasterize_display_list_with_text_engine, PixelBuffer};
use crate::SkiaBackend;

struct XorShift64(u64);

impl XorShift64 {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn range(&mut self, bound: usize) -> usize {
        (self.next() as usize) % bound.max(1)
    }

    fn f32_01(&mut self) -> f32 {
        ((self.next() & 0xFFFF) as f32) / 65535.0
    }
}

fn assert_scene_matches_fresh_display_list(
    backend: &mut SkiaBackend,
    store: &NodeStore,
    w: u32,
    h: u32,
    step_label: &str,
) {
    let clear = ColorRgba::rgb(11, 17, 32);
    let scale = backend.viewport().scale_factor;

    let mut scene_buf = PixelBuffer::new(w, h);
    backend.rasterize_with_store(store, &mut scene_buf, clear);

    backend.rebuild_display_list(store);
    let mut oracle_buf = PixelBuffer::new(w, h);
    rasterize_display_list_with_text_engine(
        backend.display_list(),
        &mut oracle_buf,
        scale,
        clear,
        backend.text_engine().as_ref(),
    );

    assert_eq!(
        scene_buf.pixels(),
        oracle_buf.pixels(),
        "software pixel mismatch against fresh DisplayList oracle at {step_label}"
    );

    #[cfg(feature = "skia")]
    {
        use crate::gpu::{CpuSkiaSurface, GpuSurfaceBackend};
        let mut surf_scene = CpuSkiaSurface::new_with_scale(w, h, scale).expect("cpu skia scene");
        let mut surf_oracle = CpuSkiaSurface::new_with_scale(w, h, scale).expect("cpu skia oracle");

        surf_scene
            .render_scene_cached_with_plugins(backend.scene(), scale, clear, None)
            .expect("render scene");
        surf_oracle
            .render_cached_with_plugins(backend.display_list(), scale, clear, None)
            .expect("render oracle");

        let mut skia_scene_buf = PixelBuffer::new(w, h);
        let mut skia_oracle_buf = PixelBuffer::new(w, h);
        surf_scene
            .copy_to_pixel_buffer(&mut skia_scene_buf)
            .expect("readback scene");
        surf_oracle
            .copy_to_pixel_buffer(&mut skia_oracle_buf)
            .expect("readback oracle");

        assert_eq!(
            skia_scene_buf.pixels(),
            skia_oracle_buf.pixels(),
            "CPU Skia pixel mismatch against fresh DisplayList oracle at {step_label}"
        );
    }
}

#[test]
fn seeded_random_mutations_match_fresh_display_list_pixel_for_pixel() {
    let mut rng = XorShift64(0xDEAD_BEEF_CAFE_BABEu64);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    let (w, h) = (260u32, 200u32);
    backend.set_viewport(
        1,
        Viewport {
            width: w as f32,
            height: h as f32,
            scale_factor: 1.5,
        },
    );

    // Build initial rich tree: scroll container + sticky header + cards + nested typography +
    // gradients + shadows + transforms + TextInput + visibility overrides.
    let (scroll_id, sticky_id, input_id, typo_parent, typo_inherit_child, typo_override_child, mut cards) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(w as f32))
            .height(Length::points(h as f32))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(15, 23, 42));

        let scroll = tx.create();
        tx.edit::<Layout>(scroll)
            .width(Length::points(w as f32))
            .height(Length::points(140.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(scroll).virtual_total_height(420.0);
        tx.edit::<Visual>(scroll)
            .overflow_y(Overflow::Scroll)
            .border_radius(8.0);

        let sticky = tx.create();
        tx.edit::<Layout>(sticky)
            .position(Position::Sticky)
            .inset_top(Length::points(0.0))
            .width(Length::points(240.0))
            .height(Length::points(22.0));
        tx.edit::<Visual>(sticky)
            .background(Rgba::rgb(30, 58, 138))
            .z_index(10);
        tx.edit::<TextContent>(sticky).text("Sticky Header");
        tx.edit::<Typography>(sticky)
            .color(Rgba::WHITE)
            .font_size(12.0)
            .set(Typography::SET_COLOR | Typography::SET_FONT_SIZE);

        let mut scroll_children = vec![sticky];
        let mut cards = Vec::new();
        for i in 0..8usize {
            let card = tx.create();
            tx.edit::<Layout>(card)
                .width(Length::points(220.0))
                .height(Length::points(36.0))
                .margin_top(Length::points(4.0));
            tx.edit::<Visual>(card)
                .background(Rgba::rgb(30 + (i as u8) * 15, 60, 110))
                .border_radius(6.0)
                .border_width(1.0)
                .border_color(Rgba::rgb(148, 163, 184));
            if i == 1 {
                tx.edit::<Visual>(card)
                    .background_fill(Some(BackgroundFillRes(BackgroundFill::linear(
                        90.0,
                        vec![
                            GradientStop::new(0.0, ColorRgba::rgb(59, 130, 246)),
                            GradientStop::new(1.0, ColorRgba::rgb(16, 185, 129)),
                        ],
                    ))));
            }
            if i == 2 {
                tx.edit::<Visual>(card)
                    .box_shadows(Some(BoxShadows::new(parse_box_shadow(
                        "2px 3px 4px rgba(0,0,0,0.55)",
                    ))));
            }
            tx.edit::<TextContent>(card).text(&format!("Card #{i}"));
            scroll_children.push(card);
            cards.push(card);
        }
        tx.set_children(scroll, &scroll_children);

        let typo_parent = tx.create();
        tx.edit::<Layout>(typo_parent)
            .width(Length::points(240.0))
            .height(Length::points(26.0))
            .flex_direction(FlexDirection::Row);
        tx.edit::<Typography>(typo_parent)
            .color(Rgba::rgb(250, 204, 21))
            .font_size(13.0)
            .set(Typography::SET_COLOR | Typography::SET_FONT_SIZE);

        let typo_inherit_child = tx.create();
        tx.edit::<Layout>(typo_inherit_child)
            .width(Length::points(110.0))
            .height(Length::points(24.0));
        tx.edit::<TextContent>(typo_inherit_child).text("Inherited");

        let typo_override_child = tx.create();
        tx.edit::<Layout>(typo_override_child)
            .width(Length::points(110.0))
            .height(Length::points(24.0));
        tx.edit::<Typography>(typo_override_child)
            .color(Rgba::rgb(244, 63, 94))
            .font_size(11.0)
            .set(Typography::SET_COLOR | Typography::SET_FONT_SIZE);
        tx.edit::<TextContent>(typo_override_child).text("Override");
        tx.set_children(typo_parent, &[typo_inherit_child, typo_override_child]);

        let input = tx.create();
        tx.edit::<Layout>(input)
            .width(Length::points(220.0))
            .height(Length::points(28.0));
        tx.edit::<Visual>(input)
            .background(Rgba::rgb(30, 41, 59))
            .border_radius(4.0);
        tx.edit::<TextInput>(input).value("Hello NVE");
        tx.edit::<Typography>(input)
            .color(Rgba::WHITE)
            .font_size(13.0)
            .set(Typography::SET_COLOR | Typography::SET_FONT_SIZE);

        tx.set_children(NodeId::ROOT, &[scroll, typo_parent, input]);
        tx.commit_into(&mut changes);
        (
            scroll,
            sticky,
            input,
            typo_parent,
            typo_inherit_child,
            typo_override_child,
            cards,
        )
    };

    backend.commit(&store, &changes).expect("initial commit");
    assert_scene_matches_fresh_display_list(&mut backend, &store, w, h, "initial");

    let _ = (sticky_id, typo_inherit_child, typo_override_child);

    // Run 48 seeded random mutations spanning EVERY dirty tier.
    for step in 0..48usize {
        match rng.range(10) {
            0 => {
                // 120 Hz scroll fast path (including fractional scroll offsets for caret/sticky parity)
                let sy = rng.f32_01() * 240.0;
                backend.set_scroll_offset(&store, scroll_id, 0.0, sy);
            }
            1 => {
                // COMPOSITE-only opacity edit
                let target = cards[rng.range(cards.len())];
                let op = 0.2 + rng.f32_01() * 0.8;
                let mut tx = store.tx();
                tx.edit::<Visual>(target).opacity(op);
                tx.commit_into(&mut changes);
                backend.commit(&store, &changes).expect("opacity commit");
                assert_eq!(
                    backend.scene().stats().last_dirty_kind,
                    Some(SceneDirtyKind::CompositeOnly),
                    "step {step} opacity-only edit must use CompositeOnly fast path"
                );
            }
            2 => {
                // COMPOSITE-only transform edit
                let target = cards[rng.range(cards.len())];
                let angle = (rng.f32_01() - 0.5) * 16.0;
                let tx_x = (rng.f32_01() - 0.5) * 10.0;
                let mut tx = store.tx();
                tx.edit::<Transform>(target)
                    .translate_x(tx_x)
                    .rotate_deg(angle);
                tx.commit_into(&mut changes);
                backend.commit(&store, &changes).expect("transform commit");
                assert_eq!(
                    backend.scene().stats().last_dirty_kind,
                    Some(SceneDirtyKind::CompositeOnly),
                    "step {step} transform-only edit must use CompositeOnly fast path"
                );
            }
            3 => {
                // COMPOSITE-only z-index reorder
                let target = cards[rng.range(cards.len())];
                let z = (rng.range(7) as i32) - 3;
                let mut tx = store.tx();
                tx.edit::<Visual>(target).z_index(z);
                tx.commit_into(&mut changes);
                backend.commit(&store, &changes).expect("z_index commit");
                assert_eq!(
                    backend.scene().stats().last_dirty_kind,
                    Some(SceneDirtyKind::CompositeOnly)
                );
            }
            4 => {
                // PAINT-only background color + border radius edit
                let target = cards[rng.range(cards.len())];
                let r = (rng.next() & 0xFF) as u8;
                let g = ((rng.next() >> 8) & 0xFF) as u8;
                let b = ((rng.next() >> 16) & 0xFF) as u8;
                let mut tx = store.tx();
                tx.edit::<Visual>(target)
                    .background(Rgba::rgb(r, g, b))
                    .border_radius((rng.range(10)) as f32);
                tx.commit_into(&mut changes);
                backend.commit(&store, &changes).expect("paint commit");
                assert_eq!(
                    backend.scene().stats().last_dirty_kind,
                    Some(SceneDirtyKind::PaintOnly)
                );
            }
            5 => {
                // Inherited typography color change on parent (override child must stay red!)
                let c = Rgba::rgb(
                    100 + (rng.range(155) as u8),
                    100 + (rng.range(155) as u8),
                    220,
                );
                let mut tx = store.tx();
                tx.edit::<Typography>(typo_parent)
                    .color(c)
                    .set(Typography::SET_COLOR | Typography::SET_FONT_SIZE);
                tx.commit_into(&mut changes);
                backend.commit(&store, &changes).expect("typo commit");
            }
            6 => {
                // Visibility hidden / visible inheritance toggle
                let vis = match rng.range(3) {
                    0 => Visibility::Hidden,
                    1 => Visibility::Visible,
                    _ => Visibility::Inherit,
                };
                let target = if rng.range(2) == 0 {
                    typo_parent
                } else {
                    cards[rng.range(cards.len())]
                };
                let mut tx = store.tx();
                tx.edit::<Visual>(target).visibility(vis);
                tx.commit_into(&mut changes);
                backend.commit(&store, &changes).expect("vis commit");
            }
            7 => {
                // Focus / caret / selection / IME preedit toggle on TextInput
                match rng.range(4) {
                    0 => backend.set_focused_node(&store, Some(input_id.raw())),
                    1 => backend.set_caret_and_selection(&store, 2, 6),
                    2 => backend.set_ime_preedit(&store, Some("あ".into()), Some((0, 3))),
                    _ => backend.set_focused_node(&store, None),
                }
            }
            8 => {
                // Structural toggle: display:none or create/remove a card
                let target = cards[rng.range(cards.len())];
                let disp = if rng.range(2) == 0 {
                    Display::None
                } else {
                    Display::Flex
                };
                let mut tx = store.tx();
                tx.edit::<Layout>(target).display(disp);
                tx.commit_into(&mut changes);
                backend.commit(&store, &changes).expect("display commit");
            }
            _ => {
                // Structural create + append card (cap at 12) or remove last
                if cards.len() < 12 && rng.range(2) == 0 {
                    let mut kids = store.children(scroll_id).to_vec();
                    let mut tx = store.tx();
                    let new_card = tx.create();
                    tx.edit::<Layout>(new_card)
                        .width(Length::points(220.0))
                        .height(Length::points(28.0));
                    tx.edit::<Visual>(new_card).background(Rgba::rgb(99, 102, 241));
                    tx.edit::<TextContent>(new_card).text("Dynamic");
                    kids.push(new_card);
                    tx.set_children(scroll_id, &kids);
                    tx.commit_into(&mut changes);
                    cards.push(new_card);
                    backend.commit(&store, &changes).expect("add card");
                } else if cards.len() > 4 {
                    let rem = cards.pop().expect("cards > 4");
                    let mut kids = store.children(scroll_id).to_vec();
                    kids.retain(|&c| c != rem);
                    let mut tx = store.tx();
                    tx.set_children(scroll_id, &kids);
                    tx.remove(rem);
                    tx.commit_into(&mut changes);
                    backend.commit(&store, &changes).expect("rem card");
                }
            }
        }
        assert_scene_matches_fresh_display_list(
            &mut backend,
            &store,
            w,
            h,
            &format!("random step {step}"),
        );
    }
}

#[test]
fn inherited_typography_stop_pruning_skips_overriding_subtree() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        1,
        Viewport {
            width: 300.0,
            height: 200.0,
            scale_factor: 1.0,
        },
    );

    let (parent, override_branch) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(200.0));
        let parent = tx.create();
        tx.edit::<Layout>(parent)
            .width(Length::points(300.0))
            .height(Length::points(200.0));
        tx.edit::<Typography>(parent)
            .color(Rgba::rgb(200, 200, 200))
            .set(Typography::SET_COLOR);

        // Branch with explicit override + 50 descendants — stop-pruning MUST NOT descend into the 50 leaves!
        let override_branch = tx.create();
        tx.edit::<Layout>(override_branch)
            .width(Length::points(150.0))
            .height(Length::points(200.0));
        tx.edit::<Typography>(override_branch)
            .color(Rgba::rgb(255, 0, 0))
            .set(Typography::SET_COLOR);
        let mut leaves = Vec::with_capacity(50);
        for _ in 0..50 {
            let leaf = tx.create();
            tx.edit::<Layout>(leaf)
                .width(Length::points(100.0))
                .height(Length::points(10.0));
            tx.edit::<TextContent>(leaf).text("Fixed Red");
            leaves.push(leaf);
        }
        tx.set_children(override_branch, &leaves);

        let inherit_leaf = tx.create();
        tx.edit::<Layout>(inherit_leaf)
            .width(Length::points(100.0))
            .height(Length::points(20.0));
        tx.edit::<TextContent>(inherit_leaf).text("Inherits");

        tx.set_children(parent, &[override_branch, inherit_leaf]);
        tx.set_children(NodeId::ROOT, &[parent]);
        tx.commit_into(&mut changes);
        (parent, override_branch)
    };
    backend.commit(&store, &changes).expect("initial commit");
    let _ = override_branch;

    let before_emitted = backend.scene().stats().chunks_emitted;
    {
        let mut tx = store.tx();
        tx.edit::<Typography>(parent)
            .color(Rgba::rgb(0, 255, 128))
            .set(Typography::SET_COLOR);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("color change");
    let emitted = backend.scene().stats().chunks_emitted - before_emitted;

    assert_eq!(
        backend.scene().stats().last_dirty_kind,
        Some(SceneDirtyKind::PaintOnly)
    );
    // Only parent + override_branch (which checks hash -> unchanged -> stops!) + inherit_leaf = 3 chunks!
    assert!(
        emitted <= 4,
        "stop-pruning must NOT re-emit the 50 descendants under overriding branch (emitted {emitted})"
    );
    assert_scene_matches_fresh_display_list(&mut backend, &store, 300, 200, "stop-pruning");
}

#[test]
fn chunk_arena_compaction_keeps_memory_bounded_under_churn() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        1,
        Viewport {
            width: 200.0,
            height: 100.0,
            scale_factor: 1.0,
        },
    );

    let card = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(200.0))
            .height(Length::points(100.0));
        let card = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(180.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(card).background(Rgba::rgb(20, 40, 80));
        tx.edit::<TextContent>(card).text("Churn frame 0000000000000000");
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
        card
    };
    backend.commit(&store, &changes).expect("init");

    for frame in 0..600u32 {
        let mut tx = store.tx();
        tx.edit::<Visual>(card)
            .background(Rgba::rgb((frame & 255) as u8, 80, 120));
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("churn frame");
    }

    assert!(
        backend.scene().arena_compactions() >= 1,
        "arena must compact dead ops under sustained paint churn"
    );
    assert!(
        backend.scene().arenas.ops.len() < 600,
        "compacted ops arena must stay bounded, got {}",
        backend.scene().arenas.ops.len()
    );
}

#[test]
fn scroll_into_view_scrolls_minimally_to_reveal_offscreen_child() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        1,
        Viewport {
            width: 200.0,
            height: 100.0,
            scale_factor: 1.0,
        },
    );

    let (scroll, target) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(200.0))
            .height(Length::points(100.0));
        let scroll = tx.create();
        tx.edit::<Layout>(scroll)
            .width(Length::points(200.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(scroll);
        tx.edit::<Visual>(scroll).overflow_y(Overflow::Scroll);
        let mut kids = Vec::new();
        for _ in 0..10 {
            let item = tx.create();
            tx.edit::<Layout>(item)
                .width(Length::points(200.0))
                .height(Length::points(40.0))
                .flex_shrink(0.0);
            kids.push(item);
        }
        let target = kids[7]; // y = 280..320
        tx.set_children(scroll, &kids);
        tx.set_children(NodeId::ROOT, &[scroll]);
        tx.commit_into(&mut changes);
        (scroll, target)
    };
    backend.commit(&store, &changes).expect("init");

    assert!(backend.scroll_into_view(&store, target));
    let (_, sy) = backend.scroll_offset(scroll.raw());
    assert!(
        (sy - 220.0).abs() <= 1.0,
        "expected minimal scroll y ~= 220 to bring y=280..320 into 0..100 viewport, got {sy}"
    );
    // Second call when already visible is a no-op.
    assert!(!backend.scroll_into_view(&store, target));
}
