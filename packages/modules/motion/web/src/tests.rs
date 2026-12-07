//! CSS formatting, spring `linear()` sampling, reduced-motion overrides, and SSR integration.

use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_motion::{EasingCurve, Motion, SpringSpec, TransitionProperty, TransitionSpec, Transitions};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

use crate::{compile_transitions, write_easing_css, MotionWebSystem};

fn easing(curve: EasingCurve) -> String {
    let mut s = String::new();
    write_easing_css(curve, &mut s);
    s
}

#[test]
fn easing_css_is_canonical_and_sanitized() {
    assert_eq!(easing(EasingCurve::Linear), "linear");
    assert_eq!(easing(EasingCurve::Ease), "ease");
    assert_eq!(easing(EasingCurve::EaseIn), "ease-in");
    assert_eq!(easing(EasingCurve::EaseOut), "ease-out");
    assert_eq!(easing(EasingCurve::EaseInOut), "ease-in-out");
    assert_eq!(
        easing(EasingCurve::CubicBezier(0.34, 1.56, 0.64, 1.0)),
        "cubic-bezier(0.34,1.56,0.64,1)"
    );
    assert_eq!(
        easing(EasingCurve::steps(4, nativeview_motion::StepPosition::JumpEnd)),
        "steps(4,jump-end)"
    );
    assert_eq!(
        easing(EasingCurve::CubicBezier(f32::NAN, f32::INFINITY, 7.0, -2.0)),
        "cubic-bezier(0,0,1,-2)"
    );
}

fn linear_stops(css: &str) -> Vec<f32> {
    let body = css.strip_prefix("linear(").and_then(|s| s.strip_suffix(')')).expect("linear()");
    body.split(',').map(|v| v.parse().expect("number")).collect()
}

/// What a browser paints for CSS `linear(stops...)` (evenly spaced stops) at progress `t`.
fn css_linear_at(stops: &[f32], t: f32) -> f32 {
    let segments = (stops.len() - 1) as f32;
    let x = t * segments;
    let i = (x.floor() as usize).min(stops.len() - 2);
    stops[i] + (stops[i + 1] - stops[i]) * (x - i as f32)
}

#[test]
fn spring_linear_easing_tracks_the_native_curve_across_damping_regimes() {
    for (name, spec, max_err) in [
        ("bouncy", SpringSpec::bouncy(), 0.02),
        ("snappy", SpringSpec::snappy(), 0.02),
        ("critical", SpringSpec::from_duration_bounce(0.4, 0.0), 0.02),
        ("overdamped", SpringSpec::from_duration_bounce(0.4, -0.6), 0.02),
        ("wobbly", SpringSpec::new(900.0, 6.0, 1.0), 0.04),
    ] {
        let curve = EasingCurve::Spring(spec);
        let stops = linear_stops(&easing(curve));
        assert!((25..=129).contains(&stops.len()), "{name}: {} stops", stops.len());
        assert_eq!((stops[0], *stops.last().expect("stop")), (0.0, 1.0), "{name}");
        let worst = (0..=4000)
            .map(|i| i as f32 / 4000.0)
            .map(|t| (css_linear_at(&stops, t) - curve.sample(t)).abs())
            .fold(0.0, f32::max);
        assert!(worst <= max_err, "{name}: piecewise-linear error {worst} > {max_err}");
    }
    // Oscillating springs get more stops than critically damped ones.
    let bouncy = linear_stops(&easing(EasingCurve::Spring(SpringSpec::bouncy()))).len();
    let critical = linear_stops(&easing(EasingCurve::Spring(SpringSpec::from_duration_bounce(0.4, 0.0)))).len();
    assert!(bouncy > critical, "{bouncy} vs {critical}");
}

#[test]
fn springs_emit_a_cubic_bezier_fallback_declaration_first() {
    let spring = TransitionSpec::spring(TransitionProperty::Opacity, SpringSpec::bouncy());
    let rule = compile_transitions([spring].into_iter()).expect("rule");
    let (legacy, modern) = rule.decls.split_once(";transition:").expect("two declarations");
    assert!(legacy.starts_with("transition:opacity ") && legacy.contains("cubic-bezier(0.34,1.56,0.64,1)"), "{legacy}");
    assert!(modern.contains("linear(0,"), "{modern}");
    let plain = compile_transitions([TransitionSpec::all(100)].into_iter()).expect("rule");
    assert_eq!(plain.decls.matches("transition:").count(), 1, "no fallback without springs");
}

#[test]
fn compiled_rules_cover_all_instant_mixed_and_opt_out_reduced_motion() {
    let specs = [
        TransitionSpec::all(200).easing(EasingCurve::Ease),
        TransitionSpec::new(TransitionProperty::BackgroundColor, 150).delay_ms(25),
    ];
    let rule = compile_transitions(specs.into_iter()).expect("rule");
    assert_eq!(rule.decls, "transition:all 200ms ease,background-color 150ms ease-out 25ms;");
    let expected_prefix = match nativeview_backend_web::CssClassNaming::default() {
        nativeview_backend_web::CssClassNaming::Readable => "nv-t-",
        nativeview_backend_web::CssClassNaming::Compact => "_p",
    };
    assert!(rule.class_name.starts_with(expected_prefix), "{}", rule.class_name);
    let rm = rule.reduced_motion_rule.expect("all instant");
    assert_eq!(rm.condition, "(prefers-reduced-motion:reduce)");
    assert_eq!(rm.decls, "transition-duration:0ms!important;transition-delay:0ms!important;");

    let mixed = [specs[0], specs[1].reduced_motion_instant(false)];
    let rm = compile_transitions(mixed.into_iter()).and_then(|r| r.reduced_motion_rule);
    assert_eq!(
        rm.expect("mixed").decls,
        "transition-duration:0ms,150ms!important;transition-delay:0ms,25ms!important;"
    );

    let opt_out = [specs[0].reduced_motion_instant(false)];
    assert!(compile_transitions(opt_out.into_iter()).expect("rule").reduced_motion_rule.is_none());
    assert!(compile_transitions(std::iter::empty()).is_none());
    // Content addressing: the base class depends only on the `transition` list (reduced-motion
    // flags live in the separate media rule); a different list gets a different class.
    let base = compile_transitions(specs.into_iter()).expect("rule").class_name;
    assert_eq!(base, compile_transitions(mixed.into_iter()).expect("rule").class_name);
    let slower = [specs[0], specs[1].delay_ms(30)];
    assert_ne!(base, compile_transitions(slower.into_iter()).expect("rule").class_name);
}

#[test]
fn registered_system_emits_transition_class_rule_through_ssr() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let n = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Motion>(n).transitions(Some(&Transitions::new([TransitionSpec::spring(
            TransitionProperty::Opacity,
            SpringSpec::snappy(),
        )])));
        tx.commit_into(&mut changes);
        n
    };
    let mut web = WebBackend::new();
    web.register_table_system(MotionWebSystem::new());
    web.commit(&store, &changes).expect("commit");
    let ssr = web.render_ssr(&store);
    let rule = compile_transitions(
        store
            .resource::<Transitions>(store.row::<Motion>(n).transitions())
            .expect("transitions")
            .iter(),
    )
    .expect("rule");
    assert!(ssr.html.contains(&rule.class_name), "class applied: {}", ssr.html);
    assert!(ssr.style_css.contains(&rule.decls), "rule emitted: {}", ssr.style_css);
    assert!(ssr.style_css.contains("linear("), "spring easing emitted as CSS linear()");
    assert!(ssr.style_css.contains("(prefers-reduced-motion:reduce)"));

    // Without the plugin the core backend knows nothing about motion.
    let bare = WebBackend::new().render_ssr(&store);
    assert!(!bare.style_css.contains("transition:"));
}

#[test]
fn inset_and_geometry_spring_compile_for_anchored_ssr_with_reduced_motion() {
    use nativeview_tables::tables::{AnchorPlacement, AnchorSizeMatch, Layout, Position, Responsive};

    assert_eq!(crate::property_css(TransitionProperty::Inset), "inset");
    let timed = compile_transitions(TransitionSpec::geometry(220).into_iter()).expect("rule");
    assert_eq!(
        timed.decls,
        "transition:inset 220ms ease-out,width 220ms ease-out,height 220ms ease-out;"
    );
    assert_eq!(
        timed.reduced_motion_rule.as_ref().expect("rm").decls,
        "transition-duration:0ms!important;transition-delay:0ms!important;"
    );

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let tab = tx.create();
        let pill = tx.create();
        tx.set_children(NodeId::ROOT, &[tab, pill]);
        tx.edit::<Responsive>(tab).anchor_name("tab-0");
        tx.edit::<Layout>(pill).position(Position::Absolute);
        tx.edit::<Responsive>(pill)
            .anchor_target("tab-0")
            .anchor_placement(AnchorPlacement::Inset)
            .anchor_size_match(AnchorSizeMatch::Both);
        tx.edit::<Motion>(pill)
            .transitions(Some(&Transitions::geometry_spring(SpringSpec::snappy())));
        tx.commit_into(&mut changes);
    }

    let mut web = WebBackend::new();
    web.register_table_system(MotionWebSystem::new());
    web.commit(&store, &changes).expect("commit");
    let ssr = web.render_ssr(&store);

    assert!(ssr.style_css.contains("anchor-name:--nv-a-tab-0;"), "{}", ssr.style_css);
    assert!(ssr.style_css.contains("position-anchor:--nv-a-tab-0;"), "{}", ssr.style_css);
    assert!(ssr.style_css.contains("top:anchor(top);left:anchor(left);"), "{}", ssr.style_css);
    assert!(
        ssr.style_css.contains("width:anchor-size(width);height:anchor-size(height);"),
        "{}",
        ssr.style_css
    );
    assert!(ssr.style_css.contains("transition:inset "), "{}", ssr.style_css);
    assert!(ssr.style_css.contains(",width "), "{}", ssr.style_css);
    assert!(ssr.style_css.contains(",height "), "{}", ssr.style_css);
    assert!(ssr.style_css.contains("linear(0,"), "{}", ssr.style_css);
    assert!(ssr.style_css.contains("(prefers-reduced-motion:reduce)"), "{}", ssr.style_css);
}

#[test]
fn adjacent_anchored_inset_transitions_emit_explicit_anchor_insets_for_web_glide() {
    use nativeview_tables::tables::{
        AnchorPlacement, Layout, Overlay, OverlayFlags, OverlayPlacement, Position, Responsive,
    };

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (animated_bottom, animated_start, static_adj, overlay_adj) = {
        let mut tx = store.tx();
        let anc = tx.create();
        let animated_bottom = tx.create();
        let animated_start = tx.create();
        let static_adj = tx.create();
        let overlay_adj = tx.create();
        tx.set_children(
            NodeId::ROOT,
            &[anc, animated_bottom, animated_start, static_adj, overlay_adj],
        );
        tx.edit::<Responsive>(anc).anchor_name("btn");

        // 1. Centered adjacent placement (`Bottom`) WITH `Inset` transition -> explicit `anchor()` + `translate`.
        tx.edit::<Layout>(animated_bottom).position(Position::Absolute);
        tx.edit::<Responsive>(animated_bottom)
            .anchor_target("btn")
            .anchor_placement(AnchorPlacement::Bottom);
        tx.edit::<Motion>(animated_bottom)
            .transitions(Some(&Transitions::new([TransitionSpec::inset(180)])));

        // 2. Edge-aligned adjacent placement (`TopEnd`) WITH `All` transition -> explicit `bottom`/`right` `anchor()`.
        tx.edit::<Layout>(animated_start).position(Position::Absolute);
        tx.edit::<Responsive>(animated_start)
            .anchor_target("btn")
            .anchor_placement(AnchorPlacement::TopEnd);
        tx.edit::<Motion>(animated_start)
            .transitions(Some(&Transitions::new([TransitionSpec::all(180)])));

        // 3. Adjacent placement with ONLY `Opacity` transition -> keeps `position-area`, no override!
        tx.edit::<Layout>(static_adj).position(Position::Absolute);
        tx.edit::<Responsive>(static_adj)
            .anchor_target("btn")
            .anchor_placement(AnchorPlacement::RightStart);
        tx.edit::<Motion>(static_adj).transitions(Some(&Transitions::new([
            TransitionSpec::new(TransitionProperty::Opacity, 180),
        ])));

        // 4. `Overlay` node with `Inset` transition -> stays untouched (`position-area` preserved).
        tx.edit::<Overlay>(overlay_adj)
            .anchor_id("btn")
            .placement(OverlayPlacement::LeftEnd)
            .options(OverlayFlags::OPEN);
        tx.edit::<Motion>(overlay_adj)
            .transitions(Some(&Transitions::new([TransitionSpec::inset(180)])));

        tx.commit_into(&mut changes);
        (animated_bottom, animated_start, static_adj, overlay_adj)
    };
    let _ = (animated_bottom, animated_start, static_adj, overlay_adj);

    let mut web = WebBackend::new();
    web.register_table_system(MotionWebSystem::new());
    web.commit(&store, &changes).expect("commit");
    let ssr = web.render_ssr(&store);

    assert!(
        ssr.style_css.contains(
            "position-area:none!important;top:anchor(bottom);left:anchor(center);translate:-50% 0;"
        ),
        "Bottom adjacent with Inset transition must emit explicit anchor() insets: {}",
        ssr.style_css
    );
    assert!(
        ssr.style_css
            .contains("position-area:none!important;bottom:anchor(top);right:anchor(right);"),
        "TopEnd adjacent with All transition must emit explicit anchor() insets: {}",
        ssr.style_css
    );
    assert!(
        !ssr.style_css.contains("left:anchor(right);top:anchor(top);"),
        "adjacent node without Inset transition must not emit anchor() override: {}",
        ssr.style_css
    );
    assert!(
        !ssr.style_css.contains("right:anchor(left);bottom:anchor(bottom);"),
        "Overlay node must not emit in-tree adjacent anchor() override: {}",
        ssr.style_css
    );
}
