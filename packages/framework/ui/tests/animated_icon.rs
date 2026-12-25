//! Integration tests for `nativeview-ui::AnimatedIcon`:
//! - All 4 `IconRenderingMode` variants (`Monochrome`, `Hierarchical`, `Palette`, `Multicolor`)
//! - All 3 `IconStyleVariant` variants (`Outline`, `Solid`, `Duotone`) + weight clamping (`1..=3`)
//! - `AnimatedIconTrigger::{Manual, OnPress, OnHover, Active(bool), Loop}` including forward
//!   `select`, explicit `deselect`, and reversed playback fallback
//! - `prefers-reduced-motion` (0 Hz poster snap to `"rest"` / `"active"`)
//! - Automatic RTL `mirror_directional`, ARIA decorative vs labelled semantics, and scoped
//!   `provide_animated_icon_registry` lookup.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{
    ColorRgba, EventBatchBuf, EventFlags, FrameId, InteractionEvent, SurfaceId, TimestampUs,
    NV_POINTER_TYPE_MOUSE,
};
use nativeview_animated_icons::{
    AnimatedIconFlags, AnimatedIconPackBuilder, AnimatedIconRegistry, OwnedAnimatedIconPack,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_interop::traits::ReducedMotion;
use nativeview_lottie::{
    read_lottie_node_with_slots, LottieAsset, LottieLoopMode, LottiePlaybackState, TickDemand,
};
use nativeview_reactive::LocalSignal;
use nativeview_tables::tables::{Accessibility, AriaRole};
use nativeview_tables::TestIdExt;
use nativeview_ui::{
    compile_icon_slots, provide_animated_icon_registry, AnimatedIcon, AnimatedIconSource,
    AnimatedIconTrigger, IconRenderingMode, IconSize, IconStyleVariant, Theme,
};
use nativeview_view::{view, ReactiveSurface, TraitValueScope};

const STATEFUL_SLOTTED_JSON: &str = r#"{
  "v": "5.12.0", "fr": 60, "ip": 0, "op": 60, "w": 24, "h": 24,
  "markers": [
    { "cm": "rest", "tm": 0, "dr": 0 },
    { "cm": "action", "tm": 0, "dr": 20 },
    { "cm": "select", "tm": 0, "dr": 30 },
    { "cm": "active", "tm": 30, "dr": 0 },
    { "cm": "deselect", "tm": 30, "dr": 30 }
  ],
  "slots": {
    "color.primary": { "p": { "a": 0, "k": [0.1, 0.2, 0.3, 1] } },
    "color.secondary": { "p": { "a": 0, "k": [0.4, 0.5, 0.6, 1] } },
    "color.accent": { "p": { "a": 0, "k": [0.7, 0.8, 0.9, 1] } },
    "color.surface": { "p": { "a": 0, "k": [1, 1, 1, 1] } },
    "style.outline": { "p": { "a": 0, "k": 100 } },
    "style.solid": { "p": { "a": 0, "k": 0 } },
    "style.tint": { "p": { "a": 0, "k": 0 } },
    "style.outline.width": { "p": { "a": 0, "k": 2 } },
    "style.outline.light": { "p": { "a": 0, "k": 0 } },
    "style.outline.regular": { "p": { "a": 0, "k": 100 } },
    "style.outline.bold": { "p": { "a": 0, "k": 0 } }
  },
  "layers": [{
    "ty": 4, "ind": 1, "ip": 0, "op": 60,
    "ks": {"a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[12,12]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}},
    "shapes": [{"ty":"gr","it":[
      {"ty":"el","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[16,16]}},
      {"ty":"fl","c":{"sid":"color.primary","a":0,"k":[0,0,0,1]},"o":{"a":0,"k":100},"r":1},
      {"ty":"tr","a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}}
    ]}]
  }]
}"#;

const FORWARD_ONLY_JSON: &str = r#"{
  "v": "5.12.0", "fr": 60, "ip": 0, "op": 40, "w": 24, "h": 24,
  "markers": [
    { "cm": "select", "tm": 0, "dr": 40 }
  ],
  "layers": [{
    "ty": 4, "ind": 1, "ip": 0, "op": 40,
    "ks": {"a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[12,12]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}},
    "shapes": [{"ty":"gr","it":[
      {"ty":"rc","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[12,12]},"r":{"a":0,"k":2}},
      {"ty":"fl","c":{"a":0,"k":[0,0,0,1]},"o":{"a":0,"k":100},"r":1},
      {"ty":"tr","a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}}
    ]}]
  }]
}"#;

#[test]
fn compile_icon_slots_covers_all_rendering_modes_style_variants_and_weights() {
    let theme = Theme::DARK;

    // 1. Hierarchical derives 100% / 45% / 22% alpha from primary.
    let primary = ColorRgba::rgba(100, 150, 200, 255);
    let hier = compile_icon_slots(
        IconRenderingMode::Hierarchical,
        IconStyleVariant::Duotone,
        1.2,
        Some(primary),
        &theme,
        true,
    )
    .expect("hierarchical slots");
    let hv = hier.view();
    let (_, p) = hv.get_by_name("color.primary").expect("primary");
    let (_, s) = hv.get_by_name("color.secondary").expect("secondary");
    let (_, a) = hv.get_by_name("color.accent").expect("accent");
    assert!((p[3] - 1.0).abs() < 0.01);
    assert!((s[3] - 0.45).abs() < 0.01);
    assert!((a[3] - 0.22).abs() < 0.01);
    assert_eq!(hv.get_by_name("style.outline").expect("outline").1[0], 100.0);
    assert_eq!(hv.get_by_name("style.tint").expect("tint").1[0], 100.0);
    assert_eq!(hv.get_by_name("style.solid").expect("solid").1[0], 0.0);
    assert_eq!(hv.get_by_name("style.outline.light").expect("light").1[0], 100.0);
    assert_eq!(hv.get_by_name("style.outline.regular").expect("reg").1[0], 0.0);
    assert_eq!(hv.get_by_name("style.outline.bold").expect("bold").1[0], 0.0);
    assert!((hv.get_by_name("style.outline.width").expect("w").1[0] - 1.2).abs() < 1e-5);

    // 2. Palette maps all four slots + Solid variant disables outline weight tiers + clamps weight.
    let pal = compile_icon_slots(
        IconRenderingMode::Palette {
            primary: ColorRgba::rgb(255, 0, 0),
            secondary: Some(ColorRgba::rgb(0, 255, 0)),
            accent: Some(ColorRgba::rgb(0, 0, 255)),
            surface: Some(ColorRgba::rgb(20, 20, 20)),
        },
        IconStyleVariant::Solid,
        4.5,
        None,
        &theme,
        true,
    )
    .expect("palette slots");
    let pv = pal.view();
    assert!((pv.get_by_name("color.primary").expect("p").1[0] - 1.0).abs() < 1e-4);
    assert!((pv.get_by_name("color.secondary").expect("s").1[1] - 1.0).abs() < 1e-4);
    assert!((pv.get_by_name("color.accent").expect("a").1[2] - 1.0).abs() < 1e-4);
    assert!(pv.get_by_name("color.surface").is_some());
    assert_eq!(pv.get_by_name("style.solid").expect("solid").1[0], 100.0);
    assert_eq!(pv.get_by_name("style.outline").expect("outline").1[0], 0.0);
    assert_eq!(pv.get_by_name("style.outline.bold").expect("bold").1[0], 0.0);
    assert_eq!(pv.get_by_name("style.outline.width").expect("w").1[0], 3.0);

    // 3. Multicolor preserves authored colors and binds color.surface for polarity adaptation.
    let multi = compile_icon_slots(
        IconRenderingMode::Multicolor,
        IconStyleVariant::Outline,
        2.8,
        Some(ColorRgba::rgb(255, 0, 0)),
        &theme,
        true,
    )
    .expect("multicolor slots");
    let mv = multi.view();
    assert!(mv.get_by_name("color.primary").is_none());
    assert!(mv.get_by_name("color.secondary").is_none());
    assert!(mv.get_by_name("color.surface").is_some());
    assert_eq!(mv.get_by_name("style.outline.bold").expect("bold").1[0], 100.0);

    // 4. Slot-free asset with default Monochrome + Outline + 2.0 weight skips slot resource.
    assert!(compile_icon_slots(
        IconRenderingMode::Monochrome,
        IconStyleVariant::Outline,
        2.0,
        None,
        &theme,
        false,
    )
    .is_none());
}

#[test]
fn animated_icon_handles_aria_rtl_reduced_motion_triggers_and_registry() {
    let slotted = LottieAsset::from_json(STATEFUL_SLOTTED_JSON).expect("slotted");
    let fwd_only = LottieAsset::from_json(FORWARD_ONLY_JSON).expect("fwd_only");

    let mut pb_builder = AnimatedIconPackBuilder::new("sig");
    pb_builder
        .add_icon(
            "arrow-right",
            &slotted,
            AnimatedIconFlags::MIRROR_RTL.union(AnimatedIconFlags::HAS_SLOTS),
        )
        .expect("add arrow");
    let reg = Arc::new(AnimatedIconRegistry::new());
    reg.mount_pack(OwnedAnimatedIconPack::from_bytes(pb_builder.build().expect("pack")).expect("owned"));

    let active_slot: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::default();
    let rev_slot: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::default();
    let reduced_slot: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::default();
    let active_cap = Rc::clone(&active_slot);
    let rev_cap = Rc::clone(&rev_slot);
    let reduced_cap = Rc::clone(&reduced_slot);
    let reg_for_view = Arc::clone(&reg);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_animated_icon_registry(Arc::clone(&reg_for_view));
        let active_sig = LocalSignal::new(false);
        let rev_active_sig = LocalSignal::new(true);
        let reduced_sig = LocalSignal::new(false);
        active_cap.set(Some(active_sig));
        rev_cap.set(Some(rev_active_sig));
        reduced_cap.set(Some(reduced_sig));
        let a2 = slotted.clone();
        let a3 = slotted.clone();
        let a4 = slotted.clone();
        let a5 = fwd_only.clone();
        TraitValueScope::<ReducedMotion, _>::new(
            move || reduced_sig.get(),
            view! {
                Node {
                    AnimatedIcon(
                        test_id: "decorative-rtl",
                        icon: AnimatedIconSource::from("sig:arrow-right"),
                        size: IconSize::Lg,
                        rendering_mode: IconRenderingMode::Hierarchical,
                        style_variant: IconStyleVariant::Duotone,
                        weight: 2.8f32,
                        trigger: AnimatedIconTrigger::Loop,
                    )
                    AnimatedIcon(
                        test_id: "active-heart",
                        icon: AnimatedIconSource::from(a2),
                        label: "Favorite",
                        trigger: move || AnimatedIconTrigger::Active(active_sig.get()),
                    )
                    AnimatedIcon(
                        test_id: "active-reverse",
                        icon: AnimatedIconSource::from(a5),
                        speed: 1.5f32,
                        trigger: move || AnimatedIconTrigger::Active(rev_active_sig.get()),
                    )
                    AnimatedIcon(
                        test_id: "press-bell",
                        icon: AnimatedIconSource::from(a3),
                        label: "Notifications",
                        trigger: AnimatedIconTrigger::OnPress,
                    )
                    AnimatedIcon(
                        test_id: "hover-sparkle",
                        icon: AnimatedIconSource::from(a4),
                        trigger: AnimatedIconTrigger::OnHover,
                    )
                }
            },
        )
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("commit 1");
    let active_sig = active_slot.get().expect("active signal mounted");
    let rev_active_sig = rev_slot.get().expect("rev signal mounted");
    let reduced_sig = reduced_slot.get().expect("reduced signal mounted");

    // 1. Named registry icon: decorative aria-hidden, RTL mirrored, Loop, Duotone + Bold slots.
    let dec_id = surface.store().find_by_test_id("decorative-rtl").expect("dec");
    let dec_a11y = surface.store().try_row::<Accessibility>(dec_id).expect("a11y");
    assert_eq!(dec_a11y.role(), Some(AriaRole::Image));
    assert!(dec_a11y.hidden());
    let (dec_cfg, _, dec_slots) =
        read_lottie_node_with_slots(surface.store(), dec_id).expect("lottie row");
    assert!(dec_cfg.mirror_directional());
    assert!(!dec_cfg.reduced_motion());
    assert_eq!(dec_cfg.loop_mode, LottieLoopMode::Loop);
    let sv = dec_slots.expect("slots");
    assert_eq!(sv.get_by_name("style.tint").expect("tint").1[0], 100.0);
    assert_eq!(sv.get_by_name("style.outline.bold").expect("bold").1[0], 100.0);

    // 2. Labelled Active(false): accessible, rests at 0 Hz on mount.
    let heart_id = surface.store().find_by_test_id("active-heart").expect("heart");
    let heart_a11y = surface.store().try_row::<Accessibility>(heart_id).expect("a11y");
    assert_eq!(heart_a11y.role(), Some(AriaRole::Image));
    assert!(!heart_a11y.hidden());
    assert_eq!(heart_a11y.label(), "Favorite");
    let (h0, h0_asset, _) = read_lottie_node_with_slots(surface.store(), heart_id).expect("h0");
    assert!(!h0.playing);
    let step0 = LottiePlaybackState::new().step(
        &h0,
        h0_asset.header().fps,
        h0_asset.header().in_frame,
        h0_asset.header().out_frame,
        h0_asset.content_hash(),
        0.016,
    );
    assert_eq!(step0.demand, TickDemand::Idle);

    // Flip Active(false) -> Active(true) (forward "select") and Active(true) -> Active(false) (reverse speed!).
    surface.in_root_scope(|| {
        active_sig.set(true);
        rev_active_sig.set(false);
    });
    surface.commit_to(FrameId(2), &mut backend).expect("commit 2");
    let (h1, _, _) = read_lottie_node_with_slots(surface.store(), heart_id).expect("h1");
    assert!(h1.playing);
    assert_eq!(h1.play_seq, 1);
    assert_eq!(h1.start_frame, Some(0.0));
    assert_eq!(h1.end_frame, Some(30.0));

    let rev_id = surface.store().find_by_test_id("active-reverse").expect("rev");
    let (r1, _, _) = read_lottie_node_with_slots(surface.store(), rev_id).expect("r1");
    assert!(r1.playing);
    assert_eq!(r1.speed, -1.5, "asset without deselect/reverse must play in reverse");
    assert_eq!(r1.start_frame, Some(0.0));
    assert_eq!(r1.end_frame, Some(40.0));

    // Flip Active(true) -> Active(false) on slotted asset with "deselect" [30, 60].
    surface.in_root_scope(|| active_sig.set(false));
    surface.commit_to(FrameId(3), &mut backend).expect("commit 3");
    let (h2, _, _) = read_lottie_node_with_slots(surface.store(), heart_id).expect("h2");
    assert!(h2.playing);
    assert_eq!(h2.play_seq, 2);
    assert_eq!(h2.start_frame, Some(30.0));
    assert_eq!(h2.end_frame, Some(60.0));
    assert_eq!(h2.speed, 1.0);

    // Enable ReducedMotion trait -> snaps to "active" / "rest" at 0 Hz idle!
    surface.in_root_scope(|| {
        active_sig.set(true);
        reduced_sig.set(true);
    });
    surface.commit_to(FrameId(4), &mut backend).expect("commit 4");
    let (dec_rm, dec_asset, _) =
        read_lottie_node_with_slots(surface.store(), dec_id).expect("dec rm");
    assert!(dec_rm.reduced_motion());
    let dec_step = LottiePlaybackState::new().step(
        &dec_rm,
        dec_asset.header().fps,
        dec_asset.header().in_frame,
        dec_asset.header().out_frame,
        dec_asset.content_hash(),
        0.016,
    );
    assert_eq!(dec_step.demand, TickDemand::Idle);
    assert_eq!(dec_step.frame, 0.0);

    let (h_rm, h_asset, _) =
        read_lottie_node_with_slots(surface.store(), heart_id).expect("heart rm");
    assert!(h_rm.reduced_motion());
    let h_step = LottiePlaybackState::new().step(
        &h_rm,
        h_asset.header().fps,
        h_asset.header().in_frame,
        h_asset.header().out_frame,
        h_asset.content_hash(),
        0.016,
    );
    assert_eq!(h_step.demand, TickDemand::Idle);
    assert_eq!(h_step.frame, 30.0);

    // 3. OnPress and OnHover fire one-shot "action" [0, 20].
    surface.in_root_scope(|| reduced_sig.set(false));
    surface.commit_to(FrameId(5), &mut backend).expect("commit 5");
    let bell_id = surface.store().find_by_test_id("press-bell").expect("bell");
    let hover_id = surface.store().find_by_test_id("hover-sparkle").expect("hover");
    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::ROOT, bell_id, TimestampUs(100), 10.0, 10.0);
    batch.push_pointer(nativeview_abi::PointerEventInput {
        surface: SurfaceId::ROOT,
        node: hover_id,
        timestamp: TimestampUs(101),
        event: InteractionEvent::PointerEnter,
        x: 10.0,
        y: 10.0,
        pointer_id: 1,
        buttons: 0,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: None,
    });
    assert!(surface.dispatch_events(batch.as_validated()));
    surface.commit_to(FrameId(6), &mut backend).expect("commit 6");

    let (bell_after, _, _) = read_lottie_node_with_slots(surface.store(), bell_id).expect("bell");
    assert!(bell_after.playing);
    assert_eq!(bell_after.play_seq, 1);
    assert_eq!(bell_after.start_frame, Some(0.0));
    assert_eq!(bell_after.end_frame, Some(20.0));

    let (hover_after, _, _) =
        read_lottie_node_with_slots(surface.store(), hover_id).expect("hover");
    assert!(hover_after.playing);
    assert_eq!(hover_after.play_seq, 1);
    assert_eq!(hover_after.start_frame, Some(0.0));
    assert_eq!(hover_after.end_frame, Some(20.0));
}
