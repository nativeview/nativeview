//! `@keyframes` / `@starting-style` CSS compilation: preset and custom bodies, `animation`
//! shorthands, reduced-motion overrides, authored-transform interplay, dedup, and SSR emission.

use nativeview_abi::{ColorRgba, Key64};
use nativeview_backend_web::{CssClassNaming, WebBackend};
use nativeview_engine::StoreBackend;
use nativeview_motion::{
    AnimationDirection, AnimationFillMode, AnimationPlayState, AnimationSpec, Animations,
    EasingCurve, IterationCount, KeyframeStep, Motion, MotionPose, ReducedMotionBehavior,
    SpringSpec, StartingPose,
};
use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore};
use nativeview_tables::tables::Transform;
use nativeview_tables::transform::Transform2D;

use crate::{compile_animations, compile_starting_style, CompiledAnimationRule, MotionWebSystem};

const R: CssClassNaming = CssClassNaming::Readable;

fn words(specs: &[AnimationSpec]) -> Vec<u32> {
    let mut w = Vec::new();
    assert!(Animations::new(specs.to_vec()).write_words(&mut w), "valid animations");
    w
}

fn compile_tf(specs: &[AnimationSpec], authored: Transform2D) -> CompiledAnimationRule {
    let w = words(specs);
    let view = nativeview_motion::AnimationsView::from_words(&w).expect("valid");
    compile_animations(view, authored, R).expect("rule")
}

fn compile(specs: &[AnimationSpec]) -> CompiledAnimationRule {
    compile_tf(specs, Transform2D::IDENTITY)
}

/// Body of the only keyframes rule, and the decls with the keyframes name replaced by `K`.
fn single(rule: &CompiledAnimationRule) -> (&str, String) {
    assert_eq!(rule.keyframes.len(), 1, "{:?}", rule.keyframes);
    let (name, body) = &rule.keyframes[0];
    assert!(name.starts_with("nv-kf-"), "{name}");
    (body.as_str(), rule.decls.replace(name.as_str(), "K"))
}

fn rm(rule: &CompiledAnimationRule) -> String {
    let rm = rule.reduced_motion_rule.as_ref().expect("reduced-motion rule");
    assert_eq!(rm.condition, "(prefers-reduced-motion:reduce)");
    rm.decls.clone()
}

#[test]
fn spin_spins_through_explicit_full_transform_endpoints() {
    let rule = compile(&[AnimationSpec::spin()]);
    let (body, decls) = single(&rule);
    assert_eq!(
        body,
        "0%{transform:translate(0,0) scale(1,1) rotate(0deg);}100%{transform:translate(0,0) scale(1,1) rotate(360deg);}"
    );
    assert_eq!(decls, "animation:K 1000ms linear 0ms infinite normal none running;");
    assert!(rule.class_name.starts_with("nv-a-"), "{}", rule.class_name);
    assert_eq!(rm(&rule), "animation:none!important;", "infinite InstantEnd is removed");
}

#[test]
fn pulse_bounce_and_ping_presets_match_tailwind() {
    let pulse = compile(&[AnimationSpec::pulse()]);
    let (body, decls) = single(&pulse);
    assert_eq!(body, "50%{opacity:0.5;}", "implicit endpoints keep the node's own opacity");
    assert_eq!(decls, "animation:K 2000ms cubic-bezier(0.4,0,0.6,1) 0ms infinite normal none running;");

    let bounce = compile(&[AnimationSpec::bounce()]);
    let (body, decls) = single(&bounce);
    assert_eq!(
        body,
        "0%{transform:translate(0,-25%) scale(1,1) rotate(0deg);animation-timing-function:cubic-bezier(0.8,0,1,1);}\
         50%{transform:translate(0,0%) scale(1,1) rotate(0deg);animation-timing-function:cubic-bezier(0,0,0.2,1);}\
         100%{transform:translate(0,-25%) scale(1,1) rotate(0deg);animation-timing-function:cubic-bezier(0.8,0,1,1);}"
    );
    assert_eq!(decls, "animation:K 1000ms ease 0ms infinite normal none running;");

    let ping = compile(&[AnimationSpec::ping()]);
    let (body, decls) = single(&ping);
    assert_eq!(
        body,
        "0%{transform:translate(0,0) scale(1,1) rotate(0deg);}\
         75%{opacity:0;transform:translate(0,0) scale(2,2) rotate(0deg);}\
         100%{opacity:0;transform:translate(0,0) scale(2,2) rotate(0deg);}"
    );
    assert_eq!(decls, "animation:K 1000ms cubic-bezier(0,0,0.2,1) 0ms infinite normal none running;");
}

#[test]
fn authored_transform_fills_unset_axes_and_implicit_endpoints() {
    let authored = Transform2D::translate(12.0, -4.0).with_scale(1.5).with_rotate(10.0).with_origin(0.0, 1.0);
    let rule = compile_tf(&[AnimationSpec::spin()], authored);
    let (body, _) = single(&rule);
    assert_eq!(
        body,
        "0%{transform:translate(12px,-4px) scale(1.5,1.5) rotate(10deg);}100%{transform:translate(12px,-4px) scale(1.5,1.5) rotate(360deg);}"
    );
    assert!(!body.contains("transform-origin"), "the authored origin stays on the node rule");
    // The authored transform is part of the content address.
    assert_ne!(rule.keyframes[0].0, compile(&[AnimationSpec::spin()]).keyframes[0].0);
}

#[test]
fn authored_skew_is_sanitized_in_keyframes() {
    let singular = Transform2D::IDENTITY.with_skew(90.0, -90.0);
    let rule = compile_tf(&[AnimationSpec::spin()], singular);
    let (body, _) = single(&rule);
    assert!(body.contains("skewX(89.9deg) skewY(-89.9deg)"), "body: {body}");

    let half_turn = Transform2D::IDENTITY.with_skew(180.0, f32::NAN);
    let rule2 = compile_tf(&[AnimationSpec::spin()], half_turn);
    let (body2, _) = single(&rule2);
    assert!(!body2.contains("skewX") && !body2.contains("skewY"), "body2: {body2}");
}

#[test]
fn custom_steps_emit_colors_radius_per_step_easing_and_timing() {
    let spec = AnimationSpec::new(
        "glow",
        800,
        [
            KeyframeStep::at(0.0).background(ColorRgba::rgb(255, 0, 0)).border_radius(4.0),
            KeyframeStep::at(0.4)
                .border_color(ColorRgba::rgba(0, 0, 255, 128))
                .text_color(ColorRgba::WHITE)
                .easing(EasingCurve::EaseIn),
            KeyframeStep::at(1.0).background(ColorRgba::TRANSPARENT).border_radius(-3.0).translate_x(20.0),
        ],
    )
    .delay_ms(150)
    .iterations(IterationCount::Finite(2.5))
    .direction(AnimationDirection::Alternate)
    .fill_mode(AnimationFillMode::Both)
    .play_state(AnimationPlayState::Paused)
    .reduced_motion(ReducedMotionBehavior::InstantEnd);
    let rule = compile(&[spec]);
    let (body, decls) = single(&rule);
    assert_eq!(
        body,
        "0%{transform:translate(0,0) scale(1,1) rotate(0deg);}\
         0%{background-color:#ff0000;border-radius:4px;}\
         40%{border-color:rgba(0,0,255,0.502);color:#ffffff;animation-timing-function:ease-in;}\
         100%{background-color:transparent;border-radius:0;transform:translate(20px,0) scale(1,1) rotate(0deg);}"
    );
    assert_eq!(decls, "animation:K 800ms ease 150ms 2.5 alternate both paused;");
    assert_eq!(
        rm(&rule),
        "animation-name:K!important;animation-duration:0ms!important;animation-delay:0ms!important;animation-play-state:paused!important;"
            .replace('K', &rule.keyframes[0].0),
        "a finite forwards-filling InstantEnd animation lands on its final pose"
    );
}

#[test]
fn reduced_motion_behaviors_compile_per_animation() {
    let base = || AnimationSpec::new("a", 500, [KeyframeStep::at(1.0).opacity(0.0).scale(0.5)]);
    let pause = compile(&[AnimationSpec::spin().reduced_motion(ReducedMotionBehavior::Pause)]);
    let name = &pause.keyframes[0].0;
    assert_eq!(
        rm(&pause),
        format!("animation-name:{name}!important;animation-duration:1000ms!important;animation-delay:0ms!important;animation-play-state:paused!important;")
    );
    assert!(compile(&[base().reduced_motion(ReducedMotionBehavior::Keep)]).reduced_motion_rule.is_none());
    assert_eq!(rm(&compile(&[base()])), "animation:none!important;", "fill none InstantEnd is removed");

    let fade = compile(&[base().reduced_motion(ReducedMotionBehavior::FadeOnly)]);
    assert_eq!(fade.keyframes.len(), 2, "full + opacity-only keyframes");
    let (full, opacity_only) = (&fade.keyframes[0], &fade.keyframes[1]);
    assert_eq!(opacity_only.1, "100%{opacity:0;}");
    assert!(full.1.contains("scale(0.5,0.5)"));
    let rm_fade = rm(&fade);
    assert!(rm_fade.starts_with(&format!("animation-name:{}!important;", opacity_only.0)), "{rm_fade}");
    // FadeOnly without an opacity channel has nothing left to play.
    assert_eq!(rm(&compile(&[AnimationSpec::spin().reduced_motion(ReducedMotionBehavior::FadeOnly)])), "animation:none!important;");

    // Mixed list: per-entry longhands, unchanged entries keep their own values.
    let mixed = compile(&[AnimationSpec::spin(), base().reduced_motion(ReducedMotionBehavior::Keep).delay_ms(20)]);
    let second = &mixed.keyframes[1].0;
    assert_eq!(
        rm(&mixed),
        format!(
            "animation-name:none,{second}!important;animation-duration:1000ms,500ms!important;animation-delay:0ms,20ms!important;animation-play-state:running,running!important;"
        )
    );
}

#[test]
fn multiple_animations_dedupe_keyframes_and_springs_get_fallbacks() {
    let spring = EasingCurve::Spring(SpringSpec::bouncy());
    let rule = compile(&[
        AnimationSpec::pulse(),
        AnimationSpec::pulse().delay_ms(1000),
        AnimationSpec::new("s", 300, [KeyframeStep::at(0.5).opacity(0.2).easing(spring)]).easing(spring),
    ]);
    assert_eq!(rule.keyframes.len(), 2, "identical bodies share one @keyframes");
    let (legacy, modern) = rule.decls.split_once(";animation:").expect("legacy + modern declarations");
    assert!(legacy.starts_with("animation:") && legacy.contains("cubic-bezier(0.34,1.56,0.64,1)"), "{legacy}");
    assert!(modern.contains("linear(0,") && modern.matches(',').count() > 2, "{modern}");
    let body = &rule.keyframes[1].1;
    let fallback = body.find("animation-timing-function:cubic-bezier(").expect("step fallback");
    assert!(fallback < body.find("animation-timing-function:linear(").expect("step spring"), "{body}");
    // Same content -> same class; any change -> new class.
    assert_eq!(compile(&[AnimationSpec::pulse()]).class_name, compile(&[AnimationSpec::pulse()]).class_name);
    assert_ne!(
        compile(&[AnimationSpec::pulse()]).class_name,
        compile(&[AnimationSpec::pulse().direction(AnimationDirection::Reverse)]).class_name
    );
    // The restart id names the keyframes: a new id with identical steps gets a new
    // `@keyframes` name (the browser restarts it, like the native engine), the same id shares it.
    let renamed = AnimationSpec::with_id(Key64::of("other"), 2000, AnimationSpec::pulse().keyframes)
        .easing(EasingCurve::CubicBezier(0.4, 0.0, 0.6, 1.0))
        .infinite();
    let (a, b) = (compile(&[renamed]), compile(&[AnimationSpec::pulse()]));
    assert_eq!(a.keyframes[0].1, b.keyframes[0].1, "same body");
    assert_ne!(a.keyframes[0].0, b.keyframes[0].0, "different id -> different @keyframes name");
    assert_ne!(a.class_name, b.class_name);
}

#[test]
fn starting_style_compiles_every_pose_channel() {
    let pose = MotionPose::new()
        .opacity(0.0)
        .background(ColorRgba::rgb(1, 2, 3))
        .border_color(ColorRgba::BLACK)
        .border_radius(12.0)
        .text_color(ColorRgba::WHITE)
        .transform(Transform2D::translate(0.0, 16.0).with_scale(0.95))
        .blur(3.5);
    let (class, decls) = compile_starting_style(&pose, R).expect("pose");
    assert!(class.starts_with("nv-ss-"), "{class}");
    assert_eq!(
        decls,
        "opacity:0;background-color:#010203;border-color:#000000;color:#ffffff;border-radius:12px;transform:translate(0,16px) scale(0.95);filter:blur(3.5px);"
    );
    let identity = MotionPose::new().transform(Transform2D::IDENTITY);
    assert_eq!(compile_starting_style(&identity, R).expect("pose").1, "transform:none;");
    assert_eq!(compile_starting_style(&MotionPose::new().blur(4.0), R).expect("blur").1, "filter:blur(4px);");
    assert_eq!(compile_starting_style(&MotionPose::new().blur(0.0), R).expect("zero blur").1, "filter:none;");
    assert_eq!(compile_starting_style(&MotionPose::new().blur(-2.0), R).expect("neg blur").1, "filter:none;");
    assert_eq!(compile_starting_style(&MotionPose::new().blur(f32::NAN), R).expect("nan blur").1, "filter:none;");
    assert!(compile_starting_style(&MotionPose::new(), R).is_none());
}

#[test]
fn ssr_emits_keyframes_animation_and_starting_style_rules() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let n = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Transform>(n).rotate_deg(15.0);
        tx.edit::<Motion>(n)
            .animations(Some(&Animations::new([AnimationSpec::spin(), AnimationSpec::pulse()])))
            .starting_pose(Some(&StartingPose(MotionPose::new().opacity(0.0))));
        tx.commit_into(&mut changes);
        n
    };
    let mut web = WebBackend::new();
    web.register_table_system(MotionWebSystem::new());
    web.commit(&store, &changes).expect("commit");
    let ssr = web.render_ssr(&store);
    let css = &ssr.style_css;
    assert!(css.contains("@keyframes nv-kf-") || css.contains("@keyframes _"), "{css}");
    assert!(css.contains("rotate(15deg);}100%{"), "authored rotation is the spin's start: {css}");
    assert!(css.contains("rotate(360deg)"), "{css}");
    assert!(css.contains(" 2000ms cubic-bezier(0.4,0,0.6,1) 0ms infinite normal none running;"), "{css}");
    let start = css.find("@starting-style{.").expect("starting-style rule");
    let rule = &css[start..];
    let class = rule["@starting-style{.".len()..].split('.').next().unwrap_or_default();
    assert!(rule.starts_with(&format!("@starting-style{{.{class}.{class}{{opacity:0;}}}}")), "{rule}");
    assert!(css[..start].rfind("@layer nv-s{").is_some(), "starting style sits in the node layer: {css}");
    assert!(ssr.html.contains(class), "starting-style class applied: {}", ssr.html);
    assert!(css.contains("@media (prefers-reduced-motion:reduce)"), "{css}");
    // Same node styling is memoized: a second resolve emits identical CSS.
    let again = web.render_ssr(&store);
    assert_eq!(again.style_css, ssr.style_css);
    let _ = n;
}

#[test]
fn motion_web_never_schedules_animation_frames() {
    for (file, src) in [
        ("lib.rs", include_str!("lib.rs")),
        ("keyframes.rs", include_str!("keyframes.rs")),
        ("scroll_anim.rs", include_str!("scroll_anim.rs")),
        ("presence/mod.rs", include_str!("presence/mod.rs")),
        ("presence/dom.rs", include_str!("presence/dom.rs")),
        ("presence/pop_pin.rs", include_str!("presence/pop_pin.rs")),
        ("backdrop/mod.rs", include_str!("backdrop/mod.rs")),
        ("backdrop/dom.rs", include_str!("backdrop/dom.rs")),
        ("backdrop/registry.rs", include_str!("backdrop/registry.rs")),
        ("waapi_dom.rs", include_str!("waapi_dom.rs")),
        ("waapi_value/mod.rs", include_str!("waapi_value/mod.rs")),
        ("waapi_value/dom/mod.rs", include_str!("waapi_value/dom/mod.rs")),
        ("waapi_value/dom/groups.rs", include_str!("waapi_value/dom/groups.rs")),
        ("waapi_value/dom/opacity.rs", include_str!("waapi_value/dom/opacity.rs")),
        ("waapi_value/dom/timers.rs", include_str!("waapi_value/dom/timers.rs")),
        ("projection/mod.rs", include_str!("projection/mod.rs")),
        ("projection/dom.rs", include_str!("projection/dom.rs")),
        ("projection/lift.rs", include_str!("projection/lift.rs")),
    ] {
        let needle = concat!("request_", "animation_frame");
        assert!(!src.contains(needle), "{file} must stay pure CSS (no rAF loop)");
        assert!(!src.contains(concat!("requestAnimation", "Frame")), "{file}");
    }
}

#[test]
fn timed_and_scroll_tracks_share_one_aligned_animation_list() {
    use nativeview_motion::{write_scroll_animations, ScrollAnimationSpec, ScrollDrivenProperty, ScrollTimelineSource};
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    tx.edit::<Motion>(n).animations(Some(&Animations::new([AnimationSpec::pulse(), AnimationSpec::spin()])));
    write_scroll_animations(&mut tx, n, &[ScrollAnimationSpec::from_to(
        ScrollDrivenProperty::TranslateY, ScrollTimelineSource::nearest_scroll(false), 0.0, 40.0,
    )]);
    tx.commit_into(&mut changes);
    use nativeview_backend_web::WebTableSystem;
    let system = MotionWebSystem::new();
    let mut patch = nativeview_store::RowPatch::new();
    patch.set_res_id(Motion::ANIMATIONS, store.row::<Motion>(n).animations());
    let mut encoded = Vec::new();
    assert!(patch.write_words(&mut encoded));
    let view = nativeview_store::RowPatchView::from_words(&encoded).unwrap();
    let mut state = String::new();
    system.write_patch_css(&store, Some(n), R, view, &mut state);
    assert!(state.contains("animation-timeline:auto,auto,scroll("), "{state}");
    assert!(state.contains("var(--nv-scroll-name-0,none)"), "{state}");
    let mut web = WebBackend::new();
    web.register_table_system(MotionWebSystem::new());
    web.commit(&store, &changes).unwrap();
    let css = web.render_ssr(&store).style_css;
    assert!(css.contains("animation-timeline:auto,auto,scroll("), "{css}");
    assert!(css.contains(",var(--nv-scroll-name-0,none)"), "{css}");
    assert!(css.contains("--nv-scroll-name-0:"), "{css}");
    assert!(css.contains("animation-name:"), "{css}");
}

#[test]
fn mixed_spring_fallback_is_valid_without_custom_property_substitution() {
    let spring = EasingCurve::Spring(SpringSpec::bouncy());
    let w = words(&[AnimationSpec::new("spring", 320, [KeyframeStep::at(1.0).opacity(1.0)]).easing(spring)]);
    let timed = nativeview_motion::AnimationsView::from_words(&w).unwrap();
    let rule = crate::keyframes::compile_with_scroll(timed, Transform2D::IDENTITY, R, &[true, false]).unwrap();
    let shorthands: Vec<_> = rule.decls.split(';').filter(|s| s.starts_with("animation:")).collect();
    assert_eq!(shorthands.len(), 2);
    assert!(shorthands[0].contains("cubic-bezier("));
    assert!(shorthands[1].contains("linear("));
    assert!(shorthands.iter().all(|s| !s.contains("var(")));
    assert!(rule.decls.contains("animation-duration:320ms,var(--nv-scroll-duration,0ms),var(--nv-scroll-duration,0ms);"));
}

#[test]
fn clearing_a_timed_state_retains_only_the_opted_in_scroll_tracks_under_reduction() {
    use nativeview_backend_web::WebTableSystem;
    use nativeview_motion::{write_scroll_animations, ScrollAnimationSpec, ScrollDrivenProperty, ScrollTimelineSource};
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    let track = |prop| ScrollAnimationSpec::from_to(prop, ScrollTimelineSource::nearest_scroll(false), 0.0, 1.0);
    write_scroll_animations(&mut tx, n, &[
        track(ScrollDrivenProperty::TranslateY).reduced_motion_instant(true),
        track(ScrollDrivenProperty::Opacity).reduced_motion_instant(false),
    ]);
    tx.commit_into(&mut ChangeSet::default());
    let mut patch = nativeview_store::RowPatch::new();
    patch.set_res_id(Motion::ANIMATIONS, nativeview_store::ResourceId::NONE);
    let mut encoded = Vec::new();
    assert!(patch.write_words(&mut encoded));
    let view = nativeview_store::RowPatchView::from_words(&encoded).unwrap();
    let mut decls = String::new();
    MotionWebSystem::new().write_patch_reduced_anim_css(&store, Some(n), R, view, &mut decls);
    assert_eq!(decls, "animation-name:none,var(--nv-scroll-name-1,none)!important;");
}
