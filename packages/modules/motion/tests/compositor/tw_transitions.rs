//! End-to-end Skia `MotionDriver` integration test for `tw!` transitions.

use nativeview_abi::{EventBatchBuf, InteractionEvent, SurfaceId};
use nativeview_backend_skia::SkiaBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_motion::MotionDriver;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_style::{tw, StyleEnv, ThemeValues};
use nativeview_tables::tables::{register_core_tables, Interaction};

#[test]
fn tw_hover_transition_drives_skia_motion_driver() {
    register_core_tables();
    let mut skia = SkiaBackend::new();
    skia.register_frame_hook(MotionDriver::new());
    skia.set_viewport(SurfaceId::ROOT, Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 });

    let theme = ThemeValues::light();
    let env = StyleEnv::default();
    let style = tw!("w-[120px] h-[44px] bg-[#0f172a] hover:bg-[#3b82f6] transition-colors duration-200 ease-linear")
        .resolve(&theme, &env);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let btn = {
        let mut tx = store.tx();
        let btn = tx.create();
        tx.set_children(NodeId::ROOT, &[btn]);
        style.apply_to_tx(&mut tx, btn);
        tx.edit::<Interaction>(btn).listen(InteractionEvent::Press);
        tx.commit_into(&mut changes);
        btn
    };

    skia.commit(&store, &changes).expect("commit");
    assert!(
        skia.resolve_mouse(&store, InteractionEvent::PointerMove, 40.0, 20.0, &mut EventBatchBuf::new())
            .changed
    );
    assert!(skia.needs_next_frame(), "tw! transition-colors must trigger Skia MotionDriver");
    assert!(skia.advance_animations(&store, 0.1));
    let mid = skia.animated_style(&store, btn).expect("live");
    assert!(
        mid.background.b > 42 && mid.background.b < 246,
        "expected mid-flight blue channel between 42 and 246, got {}",
        mid.background.b
    );
}

/// Rasterizes the corner-shape tile; `NV_SHOTS_DIR` also saves it as `skia-<name>.ppm`.
fn tile_frame(skia: &mut SkiaBackend, name: &str) -> nativeview_backend_skia::PixelBuffer {
    let mut pb = nativeview_backend_skia::PixelBuffer::new(160, 160);
    skia.rasterize(&mut pb, nativeview_abi::ColorRgba::BLACK);
    if let Ok(dir) = std::env::var("NV_SHOTS_DIR") {
        let mut ppm = format!("P6\n{} {}\n255\n", pb.width(), pb.height()).into_bytes();
        ppm.extend(pb.pixels().iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
        std::fs::write(format!("{dir}/skia-{name}.ppm"), ppm).expect("write ppm");
    }
    pb
}

#[test]
fn tw_transition_shape_morphs_corner_styles_in_skia_pixels() {
    register_core_tables();
    let mut skia = SkiaBackend::new();
    skia.register_frame_hook(MotionDriver::new());
    skia.set_viewport(SurfaceId::ROOT, Viewport { width: 160.0, height: 160.0, scale_factor: 1.0 });
    let theme = ThemeValues::light();
    let env = StyleEnv::default();
    let round = tw!("w-[120px] h-[120px] m-[20px] bg-[#2563eb] rounded-[40px] corner-round transition-shape duration-200 ease-linear")
        .resolve(&theme, &env);
    let scoop = tw!("w-[120px] h-[120px] m-[20px] bg-[#2563eb] rounded-[40px] corner-scoop transition-shape duration-200 ease-linear")
        .resolve(&theme, &env);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let tile = {
        let mut tx = store.tx();
        let tile = tx.create();
        tx.set_children(NodeId::ROOT, &[tile]);
        round.apply_to_tx(&mut tx, tile);
        tx.commit_into(&mut changes);
        tile
    };
    skia.commit(&store, &changes).expect("commit");
    let start = tile_frame(&mut skia, "round");
    // Tile spans 20..140; the corner probe (34, 34) is inside a round r40 corner, outside a scoop.
    let blue = (37, 99, 235);
    assert_eq!(start.get_rgb(34, 34), Some(blue));
    assert_eq!(start.get_rgb(80, 80), Some(blue));

    {
        let mut tx = store.tx();
        scoop.apply_to_tx(&mut tx, tile);
        tx.commit_into(&mut changes);
    }
    skia.commit(&store, &changes).expect("commit");
    assert!(skia.needs_next_frame(), "the corner-shape change animates");
    assert!(skia.advance_animations(&store, 0.1));
    let mid = tile_frame(&mut skia, "mid-round-scoop");
    // Halfway in CSS half-corner units round -> scoop is bevel: (34, 34) lies past the chamfer
    // (x + y < 60 + 40), the edge midpoint stays filled.
    assert_ne!(mid.get_rgb(34, 34), Some(blue), "mid-flight the corner is cut like a bevel");
    assert_eq!(mid.get_rgb(80, 21), Some(blue));
    assert_eq!(mid.get_rgb(45, 45), Some(blue), "a bevel keeps the corner's inner half");
    for _ in 0..20 {
        skia.advance_animations(&store, 0.016);
    }
    let end = tile_frame(&mut skia, "scoop");
    assert_ne!(end.get_rgb(45, 45), Some(blue), "a scoop cuts a quarter disk out of the corner");
    assert_eq!(end.get_rgb(80, 80), Some(blue));
    assert!(!skia.needs_next_frame());
}

#[test]
fn conditional_hover_transition_and_animate_pulse_cascade_without_base_motion_row() {
    use nativeview_motion::Motion;
    use nativeview_tables::interaction::style_rules_of;
    use nativeview_tables::rules::RuleSummaryMask;

    register_core_tables();
    let mut skia = SkiaBackend::new();
    skia.register_frame_hook(MotionDriver::new());
    skia.set_viewport(SurfaceId::ROOT, Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 });

    let theme = ThemeValues::light();
    let env = StyleEnv::default();
    let hover_tr = tw!(
        "w-[120px] h-[44px] bg-[#0f172a] hover:bg-[#3b82f6] hover:transition-colors hover:duration-200 hover:ease-linear"
    )
    .resolve(&theme, &env);
    let hover_anim = tw!("w-[120px] h-[44px] hover:animate-pulse").resolve(&theme, &env);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (btn_tr, btn_anim) = {
        let mut tx = store.tx();
        let btn_tr = tx.create();
        let btn_anim = tx.create();
        tx.set_children(NodeId::ROOT, &[btn_tr, btn_anim]);
        hover_tr.apply_to_tx(&mut tx, btn_tr);
        tx.edit::<Interaction>(btn_tr).listen(InteractionEvent::Press);
        hover_anim.apply_to_tx(&mut tx, btn_anim);
        tx.edit::<Interaction>(btn_anim).listen(InteractionEvent::Press);
        tx.commit_into(&mut changes);
        (btn_tr, btn_anim)
    };

    assert!(!store.has::<Motion>(btn_tr), "hover-only motion needs no base Motion row");
    assert!(!store.has::<Motion>(btn_anim), "hover:animate-pulse needs no base Motion row");
    assert!(style_rules_of(&store, btn_tr).expect("rules").summary_mask().contains(RuleSummaryMask::AFFECTS_MOTION));
    assert!(style_rules_of(&store, btn_anim).expect("rules").summary_mask().contains(RuleSummaryMask::AFFECTS_MOTION));

    skia.commit(&store, &changes).expect("commit");
    assert!(!skia.needs_next_frame(), "idle before hover");

    // Hover btn_tr -> conditional transition-colors activates and interpolates background color.
    assert!(
        skia.resolve_mouse(&store, InteractionEvent::PointerMove, 40.0, 20.0, &mut EventBatchBuf::new())
            .changed
    );
    assert!(skia.needs_next_frame(), "hover:transition-colors must start animation");
    assert!(skia.advance_animations(&store, 0.1));
    let mid = skia.animated_style(&store, btn_tr).expect("live");
    assert!(mid.background.b > 42 && mid.background.b < 246, "mid-flight b={}", mid.background.b);
    assert!(!skia.advance_animations(&store, 0.2));
    assert!(!skia.needs_next_frame());

    // Hover btn_anim (y = 60) -> conditional hover:animate-pulse starts keyframe animation.
    assert!(
        skia.resolve_mouse(&store, InteractionEvent::PointerMove, 40.0, 60.0, &mut EventBatchBuf::new())
            .changed
    );
    assert!(skia.needs_next_frame(), "hover:animate-pulse must play keyframes while hovered");
    assert!(skia.advance_animations(&store, 0.25));

    // Leave -> hover:animate-pulse stops immediately.
    assert!(
        skia.resolve_mouse(&store, InteractionEvent::PointerLeave, 0.0, 0.0, &mut EventBatchBuf::new())
            .changed
    );
    assert!(!skia.needs_next_frame(), "leaving hover:animate-pulse must stop keyframes");
}

#[test]
fn suppress_transitions_snaps_theme_palette_flip_on_skia_motion_driver() {
    use nativeview_style::SemanticColor;

    register_core_tables();
    let mut skia = SkiaBackend::new();
    skia.register_frame_hook(MotionDriver::new());
    skia.set_viewport(SurfaceId::ROOT, Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 });

    let light = ThemeValues::light();
    let dark = ThemeValues::dark();
    let env = StyleEnv::default();
    let style = tw!("w-[120px] h-[44px] bg-primary transition-colors duration-200 ease-linear")
        .resolve(&light, &env);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let card = {
        let mut tx = store.tx();
        let pid = tx.set_root_token_palette(light.colors);
        let card = tx.create();
        tx.set_children(NodeId::ROOT, &[card]);
        style.apply_to_tx(&mut tx, card);
        tx.commit_into(&mut changes);
        (card, pid)
    };
    let (card, pid) = card;
    skia.commit(&store, &changes).expect("commit light");
    assert_eq!(
        skia.animated_style(&store, card).expect("live").background,
        light.color(SemanticColor::Primary)
    );

    // Flip palette WITH `suppress_transitions()`: must snap directly to dark with 0 active frames.
    {
        let mut tx = store.tx();
        assert!(tx.update_token_palette(pid, dark.colors));
        tx.suppress_transitions();
        tx.commit_into(&mut changes);
    }
    assert!(changes.tokens_changed && changes.suppress_transitions);
    skia.commit(&store, &changes).expect("commit dark suppressed");
    assert!(
        !skia.needs_next_frame(),
        "suppress_transitions must prevent color interpolation across theme switch"
    );
    assert_eq!(
        skia.animated_style(&store, card).expect("live").background,
        dark.color(SemanticColor::Primary)
    );

    // Subsequent normal palette flip WITHOUT `suppress_transitions()` still animates smoothly.
    {
        let mut tx = store.tx();
        assert!(tx.update_token_palette(pid, light.colors));
        tx.commit_into(&mut changes);
    }
    assert!(changes.tokens_changed && !changes.suppress_transitions);
    skia.commit(&store, &changes).expect("commit light animated");
    assert!(skia.needs_next_frame(), "unsuppressed palette change must still transition");
}

#[test]
fn viewport_resize_and_set_reduce_animations_reevaluate_conditional_motion_rules() {
    use nativeview_compositor::CompositorFrameHook;

    register_core_tables();
    let mut skia = SkiaBackend::new();
    skia.register_frame_hook(MotionDriver::new());
    skia.set_viewport(SurfaceId::ROOT, Viewport { width: 500.0, height: 400.0, scale_factor: 1.0 });

    let theme = ThemeValues::light();
    let env = StyleEnv::default();
    let md_pulse = tw!("w-[100px] h-[40px] md:animate-pulse").resolve(&theme, &env);
    let rm_cancel = tw!("w-[100px] h-[40px] animate-pulse motion-reduce:animate-none").resolve(&theme, &env);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (resp_node, rm_node) = {
        let mut tx = store.tx();
        let resp_node = tx.create();
        let rm_node = tx.create();
        tx.set_children(NodeId::ROOT, &[resp_node, rm_node]);
        md_pulse.apply_to_tx(&mut tx, resp_node);
        rm_cancel.apply_to_tx(&mut tx, rm_node);
        tx.commit_into(&mut changes);
        (resp_node, rm_node)
    };

    // MotionDriver::watches_changes must watch Responsive, tokens_changed, and suppress_transitions.
    let probe = MotionDriver::new();
    assert!(probe.watches_changes(&changes), "watches_changes must include Responsive");
    let mut tok_ch = ChangeSet::default();
    tok_ch.tokens_changed = true;
    assert!(probe.watches_changes(&tok_ch));
    let mut sup_ch = ChangeSet::default();
    sup_ch.suppress_transitions = true;
    assert!(probe.watches_changes(&sup_ch));

    // Commit at width=500 (<768): rm_node plays animate-pulse, resp_node is idle.
    skia.commit(&store, &changes).expect("commit 500px");
    assert!(skia.needs_next_frame(), "rm_node plays animate-pulse at full motion");

    // Enabling reduced motion must update MediaEnv::reduced_motion and cancel rm_node immediately.
    skia.set_reduce_animations(&store, true);
    assert!(skia.layout_tree().scene().media_env().reduced_motion);
    assert!(!skia.needs_next_frame(), "motion-reduce:animate-none must stop keyframes immediately");

    // Disable reduced motion again, remove rm_node so we isolate md:animate-pulse on resp_node.
    skia.set_reduce_animations(&store, false);
    assert!(!skia.layout_tree().scene().media_env().reduced_motion);
    assert!(skia.needs_next_frame(), "disabling reduced motion must restart animate-pulse");
    {
        let mut tx = store.tx();
        tx.set_children(NodeId::ROOT, &[resp_node]);
        tx.remove(rm_node);
        tx.commit_into(&mut changes);
    }
    skia.commit(&store, &changes).expect("remove rm_node");
    assert!(!skia.needs_next_frame(), "md:animate-pulse must be idle below 768px");

    // Resize viewport across 768px with an EMPTY ChangeSet -> md:animate-pulse must activate!
    skia.set_viewport(SurfaceId::ROOT, Viewport { width: 900.0, height: 400.0, scale_factor: 1.0 });
    skia.commit(&store, &ChangeSet::default()).expect("commit 900px empty changes");
    assert!(
        skia.needs_next_frame(),
        "viewport resize crossing md: with empty ChangeSet must activate md:animate-pulse"
    );

    // Resize back below 768px with an EMPTY ChangeSet -> md:animate-pulse must stop!
    skia.set_viewport(SurfaceId::ROOT, Viewport { width: 500.0, height: 400.0, scale_factor: 1.0 });
    skia.commit(&store, &ChangeSet::default()).expect("commit 500px empty changes");
    assert!(
        !skia.needs_next_frame(),
        "viewport resize back below md: with empty ChangeSet must stop md:animate-pulse"
    );
}
