//! Exhaustive edge-case parity & regression tests for [`super::CompositorScene`]:
//! - `StateRules` (`:hover`, `:active`, `:focus`, `:disabled` including `display: none` toggles
//!   on `PaintOnly` commits & in-place `StateRules` resource redefinition)
//! - `display: none` ancestor child paint (no over-escalation to `sync_full_tree`)
//! - Nested transforms + group opacity edge values (`0.0`, `1.0`, `0.5`, `NaN`, `Inf`) + clip+radius
//!   under transform + `tx.detach::<Transform>()`
//! - Cross-backend Software (`push_mul`) vs CPU Skia (`save_layer_alpha_f`) group opacity semantics
//! - `z_index` on containers with children + 0-churn in-place `CompositeOnly` reorder
//! - `Image` + `ImageCache` invalidation + `SkiaTableRegistry` plugin parity
//! - Reparenting across different inherited typography & visibility + dynamic HiDPI scale changes
//! - In-place resource redefinition (gradient, box-shadow) + motion color ticks
//! - Recycled `NodeId` generation ABA safety.

use nve_abi::ColorRgba;
use nve_components::interaction::{FocusModality, InteractionState, StateStyleRule};
use nve_components::motion::{EasingCurve, TransitionProperty, TransitionSpec};
use nve_components::paint::{BackgroundFill, GradientStop};
use nve_components::style_patch::{Display as PatchDisplay, StylePatch};
use nve_components::tables::{
    parse_box_shadow, BackgroundFillRes, BoxShadows, Display, FlexDirection, Image, ImageFit,
    ImageSrc, Interaction, Layout, Motion, Overflow, StateRules, TextContent, Transform,
    Transitions, Typography, Visibility, Visual,
};
use nve_engine::{StoreBackend, Viewport};
use nve_store::wire::{Op, WireDecoder, MAGIC, VERSION};
use nve_store::{ChangeSet, Length, NodeId, NodeStore, NveTable, Resource, ResourceId, Rgba, TableSlot};

use super::oracle_tests::{assert_scene_matches_fresh_display_list, physical_dims};
use super::SceneDirtyKind;
use crate::image_cache::{encode_rgb_png, ImageCache};
#[cfg(feature = "skia")]
use crate::raster::PixelBuffer;
use crate::{SkiaBackend, SkiaSystemPaintCtx, SkiaTableSystem};

fn build_redefine_resource_frame<R: Resource>(rid: ResourceId, value: &R) -> Vec<u8> {
    let mut payload = Vec::new();
    value.encode(&mut payload);
    let mut body = Vec::with_capacity(20 + payload.len());
    body.extend_from_slice(&rid.0.to_le_bytes());
    body.extend_from_slice(&(R::KIND.0 as u32).to_le_bytes());
    body.extend_from_slice(&((R::KIND.0 >> 32) as u32).to_le_bytes());
    body.extend_from_slice(&1u32.to_le_bytes()); // ephemeral = true
    body.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    body.extend_from_slice(&payload);
    while !body.len().is_multiple_of(4) {
        body.push(0);
    }

    let mut frame = Vec::with_capacity(32 + body.len());
    frame.extend_from_slice(&MAGIC.to_le_bytes());
    frame.extend_from_slice(&VERSION.to_le_bytes());
    frame.extend_from_slice(&0u16.to_le_bytes());
    frame.extend_from_slice(&1u64.to_le_bytes());
    frame.extend_from_slice(&1u32.to_le_bytes());
    let total_words = (6 + 2 + body.len() / 4) as u32;
    frame.extend_from_slice(&total_words.to_le_bytes());
    let head = (Op::DefineResources as u32) | (1u32 << 16);
    frame.extend_from_slice(&head.to_le_bytes());
    frame.extend_from_slice(&((body.len() / 4) as u32).to_le_bytes());
    frame.extend_from_slice(&body);
    frame
}

#[test]
fn state_rules_hover_active_focus_disabled_display_none_and_resource_redef() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        1,
        Viewport {
            width: 160.0,
            height: 120.0,
            scale_factor: 1.0,
        },
    );

    let rules_v1 = StateRules::new(vec![
        StateStyleRule {
            state: InteractionState::HOVER,
            patch: StylePatch {
                background: Some(ColorRgba::rgb(20, 180, 120)),
                ..StylePatch::default()
            },
        },
        StateStyleRule {
            state: InteractionState::ACTIVE,
            patch: StylePatch {
                background: Some(ColorRgba::rgb(220, 60, 60)),
                ..StylePatch::default()
            },
        },
        StateStyleRule {
            state: InteractionState::FOCUS,
            patch: StylePatch {
                border_color: Some(ColorRgba::rgb(250, 204, 21)),
                border_width: Some(3.0),
                ..StylePatch::default()
            },
        },
        StateStyleRule {
            state: InteractionState::DISABLED,
            patch: StylePatch {
                display: Some(PatchDisplay::None),
                ..StylePatch::default()
            },
        },
    ]);

    let (btn, btn_child) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(160.0))
            .height(Length::points(120.0));
        let btn = tx.create();
        tx.edit::<Layout>(btn)
            .width(Length::points(100.0))
            .height(Length::points(50.0));
        tx.edit::<Visual>(btn).background(Rgba::rgb(50, 80, 180));
        tx.edit::<Interaction>(btn)
            .focusable(true)
            .state_rules_ephemeral(rules_v1);
        let child = tx.create();
        tx.edit::<Layout>(child)
            .width(Length::points(60.0))
            .height(Length::points(24.0));
        tx.edit::<Visual>(child).background(Rgba::rgb(240, 240, 240));
        tx.set_children(btn, &[child]);
        tx.set_children(NodeId::ROOT, &[btn]);
        tx.commit_into(&mut changes);
        (btn, child)
    };
    backend.commit(&store, &changes).expect("init");
    assert_scene_matches_fresh_display_list(&mut backend, &store, 160, 120, "state_rules init");

    // 1. :hover, :active, :focus transitions via InteractionTracker
    assert!(backend.pointer_move(&store, 20.0, 20.0));
    assert_scene_matches_fresh_display_list(&mut backend, &store, 160, 120, "state_rules hover");
    assert!(backend.pointer_down(&store, 20.0, 20.0));
    assert_scene_matches_fresh_display_list(&mut backend, &store, 160, 120, "state_rules active");
    assert!(backend.pointer_up(&store, 20.0, 20.0));
    assert!(backend.set_interaction_focus(&store, Some(btn.raw()), FocusModality::Keyboard));
    assert_scene_matches_fresh_display_list(&mut backend, &store, 160, 120, "state_rules focus");

    // 2. Neon P0: Interaction::disabled(true) routes to PaintOnly -> MUST detect display:none!
    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(btn).disabled(true);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("disable -> display:none");
    assert!(
        backend.scene().chunk_for_node(btn).is_none()
            && backend.scene().chunk_for_node(btn_child).is_none(),
        "disabled display:none must retire btn and its child subtree"
    );
    assert_scene_matches_fresh_display_list(&mut backend, &store, 160, 120, "disabled display:none");

    // 3. In-place StateRules resource redefinition while node is display:none -> removes display:none!
    let rules_rid = store.row::<Interaction>(btn).state_rules();
    let rules_v2 = StateRules::new(vec![StateStyleRule {
        state: InteractionState::DISABLED,
        patch: StylePatch {
            background: Some(ColorRgba::rgb(120, 120, 120)),
            ..StylePatch::default()
        },
    }]);
    let frame = build_redefine_resource_frame(rules_rid, &rules_v2);
    let mut dec = WireDecoder::default();
    {
        let mut tx = store.tx();
        dec.apply(&mut tx, &frame).expect("redefine StateRules");
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("redefined StateRules commit");
    assert!(
        backend.scene().chunk_for_node(btn).is_some()
            && backend.scene().chunk_for_node(btn_child).is_some(),
        "redefining StateRules resource on currently display:none node must restore chunks"
    );
    assert_scene_matches_fresh_display_list(&mut backend, &store, 160, 120, "StateRules res redef");

    // 4. Toggle back to disabled(false)
    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(btn).disabled(false);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("reenable");
    assert_scene_matches_fresh_display_list(&mut backend, &store, 160, 120, "reenabled");
}

#[test]
fn display_none_ancestor_child_paint_does_not_escalate_to_full_tree() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        1,
        Viewport {
            width: 120.0,
            height: 80.0,
            scale_factor: 1.0,
        },
    );

    let child = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(120.0))
            .height(Length::points(80.0));
        let hidden_parent = tx.create();
        tx.edit::<Layout>(hidden_parent)
            .display(Display::None)
            .width(Length::points(100.0))
            .height(Length::points(60.0));
        let child = tx.create();
        tx.edit::<Layout>(child)
            .width(Length::points(50.0))
            .height(Length::points(30.0));
        tx.edit::<Visual>(child).background(Rgba::rgb(10, 200, 30));
        tx.set_children(hidden_parent, &[child]);
        tx.set_children(NodeId::ROOT, &[hidden_parent]);
        tx.commit_into(&mut changes);
        child
    };
    backend.commit(&store, &changes).expect("init");
    let syncs_before = backend.scene().stats().layout_tree_syncs;

    {
        let mut tx = store.tx();
        tx.edit::<Visual>(child).background(Rgba::rgb(220, 40, 40));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("paint hidden child");
    assert_eq!(
        backend.scene().stats().layout_tree_syncs,
        syncs_before,
        "editing a child under a display:none ancestor must NOT escalate to sync_full_tree"
    );
    assert_scene_matches_fresh_display_list(&mut backend, &store, 120, 80, "display:none parent");
}

#[test]
fn nested_transforms_opacity_edge_values_clip_radius_and_detach_transform() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        1,
        Viewport {
            width: 200.0,
            height: 160.0,
            scale_factor: 1.0,
        },
    );

    let (outer, inner, edge_card) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(200.0))
            .height(Length::points(160.0))
            .flex_direction(FlexDirection::Row);
        let outer = tx.create();
        tx.edit::<Layout>(outer)
            .width(Length::points(90.0))
            .height(Length::points(90.0));
        tx.edit::<Visual>(outer)
            .background(Rgba::rgb(30, 64, 175))
            .border_radius(14.0)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden)
            .opacity(0.6);
        tx.edit::<Transform>(outer).translate_x(12.0).rotate_deg(8.0);

        let inner = tx.create();
        tx.edit::<Layout>(inner)
            .width(Length::points(70.0))
            .height(Length::points(70.0));
        tx.edit::<Visual>(inner)
            .background(Rgba::rgb(234, 88, 12))
            .border_radius(8.0)
            .opacity(0.75);
        tx.edit::<Transform>(inner).translate_y(10.0).scale_x(0.85);
        tx.set_children(outer, &[inner]);

        let edge_card = tx.create();
        tx.edit::<Layout>(edge_card)
            .width(Length::points(60.0))
            .height(Length::points(60.0));
        tx.edit::<Visual>(edge_card)
            .background(Rgba::rgb(16, 185, 129))
            .opacity(0.0);

        tx.set_children(NodeId::ROOT, &[outer, edge_card]);
        tx.commit_into(&mut changes);
        (outer, inner, edge_card)
    };
    backend.commit(&store, &changes).expect("init");
    assert_scene_matches_fresh_display_list(&mut backend, &store, 200, 160, "nested tf + op=0.0");

    // Exercise opacity edge values: 1.0, NaN, Inf, -Inf.
    for (label, op) in [
        ("op=1.0", 1.0f32),
        ("op=NaN", f32::NAN),
        ("op=Inf", f32::INFINITY),
        ("op=0.5", 0.5),
    ] {
        let mut tx = store.tx();
        tx.edit::<Visual>(edge_card).opacity(op);
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect(label);
        assert_scene_matches_fresh_display_list(&mut backend, &store, 200, 160, label);
    }

    // Exercise tx.detach::<Transform>()
    {
        let mut tx = store.tx();
        tx.detach::<Transform>(outer);
        tx.detach::<Transform>(inner);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("detach transform");
    assert_scene_matches_fresh_display_list(&mut backend, &store, 200, 160, "detach transform");
}

#[cfg(feature = "skia")]
#[test]
fn cross_backend_group_opacity_semantics_non_overlapping_and_overlapping() {
    use crate::gpu::{CpuSkiaSurface, GpuSurfaceBackend};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        1,
        Viewport {
            width: 120.0,
            height: 80.0,
            scale_factor: 1.0,
        },
    );

    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(120.0))
            .height(Length::points(80.0))
            .flex_direction(FlexDirection::Row);

        // 1. Non-overlapping translucent leaf (Software push_mul == Skia save_layer_alpha_f)
        let single = tx.create();
        tx.edit::<Layout>(single)
            .width(Length::points(40.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(single)
            .background(Rgba::rgb(200, 100, 50))
            .opacity(0.5);

        // 2. Overlapping opaque parent (red) + opaque child (green) inside 0.5 opacity group:
        //    Skia save_layer_alpha_f composites green over red offscreen -> pure green @ 0.5 alpha
        //    over black (~0, 128, 0), whereas Software push_mul blends red @ 0.5 then green @ 0.5
        //    leaving visible red channel (~64, 128, 0).
        let group = tx.create();
        tx.edit::<Layout>(group)
            .width(Length::points(40.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(group)
            .background(Rgba::rgb(255, 0, 0))
            .opacity(0.5);
        let child = tx.create();
        tx.edit::<Layout>(child)
            .width(Length::points(40.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(child).background(Rgba::rgb(0, 255, 0));
        tx.set_children(group, &[child]);

        // 3. Empty translucent container (tests deferred save_layer_alpha_f elision in Skia sink).
        let empty_group = tx.create();
        tx.edit::<Layout>(empty_group)
            .width(Length::points(40.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(empty_group).opacity(0.35);

        tx.set_children(NodeId::ROOT, &[single, group, empty_group]);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("init");

    let mut soft_buf = PixelBuffer::new(120, 80);
    backend.rasterize(&mut soft_buf, ColorRgba::BLACK);

    let mut skia_surf = CpuSkiaSurface::new(120, 80).expect("cpu skia");
    skia_surf
        .render_scene_cached_with_plugins(backend.scene(), 1.0, ColorRgba::BLACK, None)
        .expect("skia render");
    let mut skia_buf = PixelBuffer::new(120, 80);
    skia_surf.copy_to_pixel_buffer(&mut skia_buf).expect("readback");

    // Non-overlapping single rect matches across Software & Skia within ±2/255 rounding.
    let (sr, sg, sb) = soft_buf.get_rgb(20, 20).expect("soft single");
    let (kr, kg, kb) = skia_buf.get_rgb(20, 20).expect("skia single");
    assert!(
        sr.abs_diff(kr) <= 2 && sg.abs_diff(kg) <= 2 && sb.abs_diff(kb) <= 2,
        "non-overlapping opacity must match across Software ({sr},{sg},{sb}) & Skia ({kr},{kg},{kb})"
    );

    // Overlapping group: Skia isolated offscreen compositing has near-zero red bleed.
    let (gr, gg, _gb) = skia_buf.get_rgb(60, 20).expect("skia group");
    assert!(
        gr <= 2 && gg >= 120,
        "Skia save_layer_alpha_f must isolate opaque green child over red parent (got {gr},{gg})"
    );
    // Empty translucent container leaves clear black background untouched.
    assert_eq!(skia_buf.get_rgb(100, 20), Some((0, 0, 0)));
}

#[test]
fn z_index_on_nodes_with_children_and_inplace_composite_reorder() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        1,
        Viewport {
            width: 120.0,
            height: 120.0,
            scale_factor: 1.0,
        },
    );

    let (box_a, box_b) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(120.0))
            .height(Length::points(120.0));
        let box_a = tx.create();
        tx.edit::<Layout>(box_a)
            .position(nve_components::tables::Position::Absolute)
            .inset_left(Length::points(10.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(70.0))
            .height(Length::points(70.0));
        tx.edit::<Visual>(box_a).background(Rgba::rgb(220, 38, 38)).z_index(1);
        let child_a = tx.create();
        tx.edit::<Layout>(child_a)
            .width(Length::points(40.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(child_a).background(Rgba::rgb(254, 202, 202));
        tx.set_children(box_a, &[child_a]);

        let box_b = tx.create();
        tx.edit::<Layout>(box_b)
            .position(nve_components::tables::Position::Absolute)
            .inset_left(Length::points(25.0))
            .inset_top(Length::points(25.0))
            .width(Length::points(70.0))
            .height(Length::points(70.0));
        tx.edit::<Visual>(box_b).background(Rgba::rgb(37, 99, 235)).z_index(2);
        let child_b = tx.create();
        tx.edit::<Layout>(child_b)
            .width(Length::points(40.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(child_b).background(Rgba::rgb(191, 219, 254));
        tx.set_children(box_b, &[child_b]);

        tx.set_children(NodeId::ROOT, &[box_a, box_b]);
        tx.commit_into(&mut changes);
        (box_a, box_b)
    };
    backend.commit(&store, &changes).expect("init");
    assert_scene_matches_fresh_display_list(&mut backend, &store, 120, 120, "z_index init");

    let emitted_before = backend.scene().stats().chunks_emitted;
    let dead_before = backend.scene().arenas.dead_children;
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(box_a).z_index(10);
        tx.edit::<Visual>(box_b).z_index(1);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("z_index swap");
    assert_eq!(
        backend.scene().stats().last_dirty_kind,
        Some(SceneDirtyKind::CompositeOnly)
    );
    assert_eq!(backend.scene().stats().chunks_emitted, emitted_before);
    assert_eq!(backend.scene().arenas.dead_children, dead_before);
    assert_scene_matches_fresh_display_list(&mut backend, &store, 120, 120, "z_index swapped");
}

#[derive(nve_store::NveTable)]
#[nve_table(name = "nve.test.oracle_edge.plugin", storage = "sparse", flags = "publish")]
#[allow(dead_code)]
struct EdgePluginTable {
    #[effect(paint)]
    color: u32,
}

struct EdgePluginSystem;

impl SkiaTableSystem for EdgePluginSystem {
    fn slot(&self) -> TableSlot {
        EdgePluginTable::slot()
    }

    fn paint_node(&self, ctx: &mut SkiaSystemPaintCtx<'_>, store: &NodeStore, node: NodeId) {
        if let Some(row) = store.try_row::<EdgePluginTable>(node) {
            let c = ColorRgba::from_u32(row.color());
            let x0 = (ctx.rect.x.floor().max(0.0) as u32).min(ctx.buffer.width());
            let y0 = (ctx.rect.y.floor().max(0.0) as u32).min(ctx.buffer.height());
            let x1 = ((ctx.rect.x + ctx.rect.width).ceil().max(0.0) as u32).min(ctx.buffer.width());
            let y1 = ((ctx.rect.y + ctx.rect.height).ceil().max(0.0) as u32).min(ctx.buffer.height());
            for y in y0..y1 {
                for x in x0..x1 {
                    ctx.buffer.blend_pixel(x as i32, y as i32, c, ctx.opacity);
                }
            }
        }
    }
}

#[test]
fn image_cache_invalidation_and_table_plugin_parity() {
    let _img_guard = crate::image_cache::lock_shared_image_cache();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.register_table_system(EdgePluginSystem);
    backend.set_viewport(
        1,
        Viewport {
            width: 120.0,
            height: 80.0,
            scale_factor: 1.0,
        },
    );

    let png_a = encode_rgb_png(4, 4, &[240, 40, 40].repeat(16)).expect("png a");
    let png_b = encode_rgb_png(4, 4, &[40, 220, 80].repeat(16)).expect("png b");
    let uri_a = format!("data:image/png;base64,{}", encode_base64(&png_a));
    let uri_b = format!("data:image/png;base64,{}", encode_base64(&png_b));

    let (img_node, plug_node) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(120.0))
            .height(Length::points(80.0))
            .flex_direction(FlexDirection::Row);
        let img = tx.create();
        tx.edit::<Layout>(img)
            .width(Length::points(50.0))
            .height(Length::points(50.0));
        tx.edit::<Image>(img)
            .src(Some(ImageSrc::Url(uri_a.clone())))
            .fit(ImageFit::Fill);

        let plug = tx.create();
        tx.edit::<Layout>(plug)
            .width(Length::points(50.0))
            .height(Length::points(50.0));
        tx.edit::<EdgePluginTable>(plug)
            .color(ColorRgba::rgb(120, 80, 240).to_u32());

        tx.set_children(NodeId::ROOT, &[img, plug]);
        tx.commit_into(&mut changes);
        (img, plug)
    };
    backend.commit(&store, &changes).expect("init");
    assert_scene_matches_fresh_display_list(&mut backend, &store, 120, 80, "img + plugin init");

    // Decode sibling image into shared cache & clear cache -> live scene must stay identical to oracle.
    let _ = ImageCache::shared().get_or_decode(&uri_b);
    assert_scene_matches_fresh_display_list(&mut backend, &store, 120, 80, "after sibling decode");
    ImageCache::shared().clear();
    assert_scene_matches_fresh_display_list(&mut backend, &store, 120, 80, "after ImageCache clear");

    // Mutate plugin table & swap image src.
    {
        let mut tx = store.tx();
        tx.edit::<EdgePluginTable>(plug_node)
            .color(ColorRgba::rgb(250, 180, 20).to_u32());
        tx.edit::<Image>(img_node)
            .src(Some(ImageSrc::Url(uri_b)));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("update img+plugin");
    assert_scene_matches_fresh_display_list(&mut backend, &store, 120, 80, "updated img+plugin");
}

#[test]
fn reparenting_typography_visibility_and_dynamic_hidpi_scale_changes() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        1,
        Viewport {
            width: 180.0,
            height: 100.0,
            scale_factor: 1.0,
        },
    );

    let (p1, p2, child) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(180.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Row);
        let p1 = tx.create();
        tx.edit::<Layout>(p1)
            .width(Length::points(90.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(p1).visibility(Visibility::Hidden);
        tx.edit::<Typography>(p1)
            .color(Rgba::rgb(240, 50, 50))
            .font_size(14.0)
            .set(Typography::SET_COLOR | Typography::SET_FONT_SIZE);

        let p2 = tx.create();
        tx.edit::<Layout>(p2)
            .width(Length::points(90.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(p2).visibility(Visibility::Visible);
        tx.edit::<Typography>(p2)
            .color(Rgba::rgb(50, 230, 120))
            .font_size(11.0)
            .set(Typography::SET_COLOR | Typography::SET_FONT_SIZE);

        let child = tx.create();
        tx.edit::<Layout>(child)
            .width(Length::points(80.0))
            .height(Length::points(30.0));
        tx.edit::<TextContent>(child).text("Moved");
        tx.set_children(p1, &[child]);
        tx.set_children(NodeId::ROOT, &[p1, p2]);
        tx.commit_into(&mut changes);
        (p1, p2, child)
    };
    backend.commit(&store, &changes).expect("init");
    assert_scene_matches_fresh_display_list(&mut backend, &store, 180, 100, "before reparent");

    // Reparent `child` from hidden/red p1 into visible/green p2.
    {
        let mut tx = store.tx();
        tx.set_children(p1, &[]);
        tx.set_children(p2, &[child]);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("reparent");
    assert_scene_matches_fresh_display_list(&mut backend, &store, 180, 100, "after reparent");

    // Dynamic HiDPI scale changes: 1.0 -> 2.0 -> 1.25.
    for scale in [2.0f32, 1.25f32] {
        backend.set_viewport(
            1,
            Viewport {
                width: 180.0,
                height: 100.0,
                scale_factor: scale,
            },
        );
        backend
            .commit(&store, &ChangeSet::default())
            .expect("scale commit");
        assert_scene_matches_fresh_display_list(
            &mut backend,
            &store,
            180,
            100,
            &format!("scale {scale}"),
        );
    }
}

#[test]
fn in_place_resource_redef_gradient_shadow_motion_color_and_recycled_node_id_aba() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        1,
        Viewport {
            width: 180.0,
            height: 120.0,
            scale_factor: 1.0,
        },
    );

    let (grad_node, anim_node, temp_node) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(180.0))
            .height(Length::points(120.0))
            .flex_direction(FlexDirection::Column);

        let grad_node = tx.create();
        tx.edit::<Layout>(grad_node)
            .width(Length::points(120.0))
            .height(Length::points(36.0));
        tx.edit::<Visual>(grad_node)
            .background_fill_ephemeral(BackgroundFillRes(BackgroundFill::linear(
                0.0,
                vec![
                    GradientStop::new(0.0, ColorRgba::rgb(255, 0, 0)),
                    GradientStop::new(1.0, ColorRgba::rgb(0, 0, 255)),
                ],
            )))
            .box_shadows_ephemeral(BoxShadows::new(parse_box_shadow("2px 2px 3px rgba(0,0,0,0.5)")));

        let anim_node = tx.create();
        tx.edit::<Layout>(anim_node)
            .width(Length::points(120.0))
            .height(Length::points(36.0));
        tx.edit::<Visual>(anim_node).background(Rgba::rgb(20, 40, 80));
        tx.edit::<Typography>(anim_node)
            .color(Rgba::rgb(255, 255, 255))
            .set(Typography::SET_COLOR);
        tx.edit::<TextContent>(anim_node).text("Color Tick");
        tx.edit::<Motion>(anim_node)
            .transitions(Some(Transitions::new(vec![
                TransitionSpec {
                    property: TransitionProperty::BackgroundColor,
                    duration_ms: 200,
                    delay_ms: 0,
                    easing: EasingCurve::Linear,
                    reduced_motion_instant: true,
                },
                TransitionSpec {
                    property: TransitionProperty::Color,
                    duration_ms: 200,
                    delay_ms: 0,
                    easing: EasingCurve::Linear,
                    reduced_motion_instant: true,
                },
            ])));

        let temp_node = tx.create();
        tx.edit::<Layout>(temp_node)
            .width(Length::points(120.0))
            .height(Length::points(30.0));
        tx.edit::<Visual>(temp_node).background(Rgba::rgb(240, 20, 20));
        tx.edit::<TextContent>(temp_node).text("Gen 1");

        tx.set_children(NodeId::ROOT, &[grad_node, anim_node, temp_node]);
        tx.commit_into(&mut changes);
        (grad_node, anim_node, temp_node)
    };
    backend.commit(&store, &changes).expect("init");
    assert_scene_matches_fresh_display_list(&mut backend, &store, 180, 120, "res+motion init");

    // 1. In-place gradient & box-shadow resource redefinition via Op::DefineResources.
    let grad_rid = store.row::<Visual>(grad_node).background_fill();
    let shadow_rid = store.row::<Visual>(grad_node).box_shadows();
    let grad_frame = build_redefine_resource_frame(
        grad_rid,
        &BackgroundFillRes(BackgroundFill::linear(
            90.0,
            vec![
                GradientStop::new(0.0, ColorRgba::rgb(16, 185, 129)),
                GradientStop::new(1.0, ColorRgba::rgb(245, 158, 11)),
            ],
        )),
    );
    let shadow_frame = build_redefine_resource_frame(
        shadow_rid,
        &BoxShadows::new(parse_box_shadow("4px 5px 6px rgba(255,0,128,0.8)")),
    );
    let mut dec = WireDecoder::default();
    {
        let mut tx = store.tx();
        dec.apply(&mut tx, &grad_frame).expect("redef grad");
        dec.apply(&mut tx, &shadow_frame).expect("redef shadow");
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("in-place res redef");
    assert_scene_matches_fresh_display_list(&mut backend, &store, 180, 120, "in-place grad+shadow");

    // 2. Motion BackgroundColor + text Color ticks.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(anim_node).background(Rgba::rgb(220, 80, 20));
        tx.edit::<Typography>(anim_node)
            .color(Rgba::rgb(20, 240, 180))
            .set(Typography::SET_COLOR);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("trigger color motion");
    assert!(backend.advance_animations(&store, 0.1));
    assert_scene_matches_fresh_display_list(&mut backend, &store, 180, 120, "motion color tick");

    // 3. Recycled NodeId index with bumped generation (ABA safety across frame recycling).
    let old_idx = temp_node.index();
    {
        let mut tx = store.tx();
        tx.remove(temp_node);
        tx.set_children(NodeId::ROOT, &[grad_node, anim_node]);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("aba remove");
    assert!(backend.scene().live_chunk_idx(temp_node).is_none());

    let recycled_node = {
        let mut tx = store.tx();
        let replacement = tx.create();
        tx.edit::<Layout>(replacement)
            .width(Length::points(120.0))
            .height(Length::points(30.0));
        tx.edit::<Visual>(replacement).background(Rgba::rgb(34, 197, 94));
        tx.edit::<TextContent>(replacement).text("Gen 2");
        tx.set_children(NodeId::ROOT, &[grad_node, anim_node, replacement]);
        tx.commit_into(&mut changes);
        replacement
    };
    backend.commit(&store, &changes).expect("aba replace");
    assert_eq!(
        recycled_node.index(),
        old_idx,
        "test setup expects NodeStore to recycle freed slot index"
    );
    assert_ne!(recycled_node, temp_node);
    assert!(
        backend.scene().live_chunk_idx(temp_node).is_none(),
        "stale generation NodeId MUST NOT alias live recycled chunk"
    );
    assert!(backend.scene().live_chunk_idx(recycled_node).is_some());
    assert_scene_matches_fresh_display_list(&mut backend, &store, 180, 120, "recycled NodeId ABA");

    // Keep physical_dims helper explicitly exercised.
    assert_eq!(physical_dims(180, 120, 1.5), (270, 180));
}

fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}
