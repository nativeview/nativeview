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

#[test]
fn scroll_driven_css_compiles_scroll_and_view_timelines_with_ranges_and_reduced_motion() {
    use nativeview_motion::{
        write_scroll_animations, KeyframeStop, ScrollAnimationSpec, ScrollAnimations,
        ScrollDrivenProperty, ScrollTimelineSource, ViewTimelineRange,
    };

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroll_node, view_node, mixed_rm_node) = {
        let mut tx = store.tx();
        let a = tx.create();
        let b = tx.create();
        let c = tx.create();
        tx.set_children(NodeId::ROOT, &[a, b, c]);

        // 1. NearestScroll block + combined TranslateX/Y + multi-stop eased Opacity.
        write_scroll_animations(
            &mut tx,
            a,
            &[
                ScrollAnimationSpec::new(
                    ScrollDrivenProperty::Opacity,
                    ScrollTimelineSource::nearest_scroll(false),
                    [
                        KeyframeStop::eased(0.0, 0.0, EasingCurve::EaseOut),
                        KeyframeStop::linear(0.5, 0.8),
                        KeyframeStop::linear(1.0, 1.0),
                    ],
                ),
                ScrollAnimationSpec::from_to(
                    ScrollDrivenProperty::TranslateX,
                    ScrollTimelineSource::nearest_scroll(false),
                    0.0,
                    30.0,
                ),
                ScrollAnimationSpec::from_to(
                    ScrollDrivenProperty::TranslateY,
                    ScrollTimelineSource::nearest_scroll(false),
                    20.0,
                    -40.0,
                ),
            ],
        );

        // 2. View timeline with all 4 ranges, inline/block, insets, scale pair, rotate, border-radius.
        write_scroll_animations(
            &mut tx,
            b,
            &[
                ScrollAnimationSpec::from_to(
                    ScrollDrivenProperty::ScaleX,
                    ScrollTimelineSource::view_with_insets(false, ViewTimelineRange::Entry, 16.0, 16.0),
                    0.8,
                    1.0,
                ),
                ScrollAnimationSpec::from_to(
                    ScrollDrivenProperty::ScaleY,
                    ScrollTimelineSource::view_with_insets(false, ViewTimelineRange::Entry, 16.0, 16.0),
                    0.8,
                    1.0,
                ),
                ScrollAnimationSpec::from_to(
                    ScrollDrivenProperty::RotateDeg,
                    ScrollTimelineSource::view_with_insets(true, ViewTimelineRange::Contain, 10.0, 30.0),
                    -10.0,
                    10.0,
                ),
                ScrollAnimationSpec::from_to(
                    ScrollDrivenProperty::BorderRadius,
                    ScrollTimelineSource::view(false, ViewTimelineRange::Exit),
                    0.0,
                    24.0,
                ),
            ],
        );

        // 3. Mixed reduced_motion_instant (one disabled, one kept) + horizontal NearestScroll with insets.
        write_scroll_animations(
            &mut tx,
            c,
            &[
                ScrollAnimationSpec::from_to(
                    ScrollDrivenProperty::Opacity,
                    ScrollTimelineSource::nearest_scroll_with_insets(true, 20.0, 40.0),
                    0.2,
                    1.0,
                )
                .reduced_motion_instant(true),
                ScrollAnimationSpec::from_to(
                    ScrollDrivenProperty::ScaleX,
                    ScrollTimelineSource::view(false, ViewTimelineRange::Cover),
                    0.0,
                    1.0,
                )
                .reduced_motion_instant(false),
            ],
        );

        tx.commit_into(&mut changes);
        (a, b, c)
    };

    // Direct compile checks for all 3 nodes.
    let rule_a = crate::compile_scroll_animations(
        store
            .resource::<ScrollAnimations>(store.row::<Motion>(scroll_node).scroll_animations())
            .unwrap(),
    )
    .expect("rule_a");
    assert_eq!(rule_a.keyframes.len(), 3, "each channel emits an independent @keyframes track");
    assert_eq!(rule_a.supports_condition, "(animation-timeline:scroll())");
    assert!(rule_a.properties.iter().any(|(k, css)| *k == "--nv-stx" && css.contains("syntax:\"<length>\"")));
    assert!(rule_a.properties.iter().any(|(k, css)| *k == "--nv-sty" && css.contains("syntax:\"<length>\"")));
    assert!(rule_a.keyframes[0].1.contains("0%{opacity:0;animation-timing-function:ease-out}50%{opacity:0.8}100%{opacity:1}"));
    assert!(rule_a.keyframes[1].1.contains("0%{--nv-stx:0px}100%{--nv-stx:30px}"));
    assert!(rule_a.keyframes[2].1.contains("0%{--nv-sty:20px}100%{--nv-sty:-40px}"));
    assert!(rule_a.decls.contains("transform:translate(var(--nv-stx),var(--nv-sty));"), "{}", rule_a.decls);
    assert!(rule_a.decls.contains("animation-timing-function:linear;"));
    assert!(rule_a.decls.contains("animation-fill-mode:both;"));
    assert!(rule_a.decls.contains("animation-timeline:scroll(nearest block),scroll(nearest block),scroll(nearest block);"));
    assert!(!rule_a.decls.contains("animation-range:"), "zero-inset NearestScroll needs no animation-range");
    assert_eq!(
        rule_a.reduced_motion_rule.as_ref().unwrap().decls,
        "animation:none!important;"
    );

    let rule_b = crate::compile_scroll_animations(
        store
            .resource::<ScrollAnimations>(store.row::<Motion>(view_node).scroll_animations())
            .unwrap(),
    )
    .expect("rule_b");
    assert_eq!(rule_b.keyframes.len(), 4, "ScaleX, ScaleY, RotateDeg, BorderRadius stay independent");
    assert_eq!(rule_b.supports_condition, "(animation-timeline:view())");
    assert!(rule_b.keyframes[0].1.contains("0%{--nv-ssx:0.8}100%{--nv-ssx:1}"));
    assert!(rule_b.keyframes[1].1.contains("0%{--nv-ssy:0.8}100%{--nv-ssy:1}"));
    assert!(rule_b.keyframes[2].1.contains("0%{--nv-srot:-10deg}100%{--nv-srot:10deg}"));
    assert!(rule_b.keyframes[3].1.contains("0%{border-radius:0px}100%{border-radius:24px}"));
    assert!(
        rule_b.decls.contains("transform:scale(var(--nv-ssx),var(--nv-ssy)) rotate(var(--nv-srot));"),
        "{}",
        rule_b.decls
    );
    assert!(
        rule_b.decls.contains("animation-timeline:view(block 16px),view(block 16px),view(inline 10px 30px),view(block);"),
        "{}",
        rule_b.decls
    );
    assert!(rule_b.decls.contains("animation-range:entry,entry,contain,exit;"), "{}", rule_b.decls);

    let rule_c = crate::compile_scroll_animations(
        store
            .resource::<ScrollAnimations>(store.row::<Motion>(mixed_rm_node).scroll_animations())
            .unwrap(),
    )
    .expect("rule_c");
    assert_eq!(
        rule_c.supports_condition,
        "(animation-timeline:scroll()) and (animation-timeline:view())"
    );
    assert!(rule_c.decls.contains("animation-timeline:scroll(nearest inline),view(block);"), "{}", rule_c.decls);
    assert!(rule_c.decls.contains("animation-range:20px calc(100% - 40px),cover;"), "{}", rule_c.decls);
    let rm_c = rule_c.reduced_motion_rule.as_ref().expect("mixed reduced motion");
    assert!(rm_c.decls.starts_with("animation-name:none,") && rm_c.decls.ends_with("!important;"), "{}", rm_c.decls);

    // End-to-end WebBackend SSR emits deduplicated @property, @keyframes, @supports-gated class rules,
    // and @media reduced-motion rules.
    let mut web = WebBackend::new();
    web.register_table_system(MotionWebSystem::new());
    web.commit(&store, &changes).expect("commit");
    let ssr = web.render_ssr(&store);
    assert!(ssr.style_css.contains("@property --nv-stx{"), "{}", ssr.style_css);
    assert!(ssr.style_css.contains("@property --nv-sty{"), "{}", ssr.style_css);
    assert!(ssr.style_css.contains("@keyframes "), "{}", ssr.style_css);
    assert!(
        ssr.style_css.contains("@supports (animation-timeline:scroll()){."),
        "scroll animations must be gated by @supports: {}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("@supports (animation-timeline:view()){."),
        "view animations must be gated by @supports: {}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("@supports (animation-timeline:scroll()) and (animation-timeline:view()){."),
        "mixed scroll+view animations must gate on both: {}",
        ssr.style_css
    );
    assert!(ssr.style_css.contains("animation-range:entry,entry,contain,exit;"), "{}", ssr.style_css);
    assert!(ssr.style_css.contains("@media (prefers-reduced-motion:reduce)"), "{}", ssr.style_css);
    assert!(ssr.style_css.contains("animation:none!important;"), "{}", ssr.style_css);
}

#[test]
fn scroll_driven_css_preserves_cross_timeline_authored_transform_easings_step_jumps_and_nested_clip() {
    use nativeview_motion::{
        write_scroll_animations, KeyframeStop, ScrollAnimationSpec, ScrollDrivenProperty,
        ScrollTimelineSource,
    };
    use nativeview_tables::tables::{Scroll, ScrollAxes, Transform};

    // -0.0 canonicalization in timeline_eq.
    assert!(crate::timeline_eq(
        ScrollTimelineSource::nearest_scroll_with_insets(true, -0.0, 10.0),
        ScrollTimelineSource::nearest_scroll_with_insets(true, 0.0, 10.0),
    ));

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let outer_v = tx.create();
        tx.edit::<Scroll>(outer_v).axes(ScrollAxes::Vertical);
        let inner_h = tx.create();
        tx.edit::<Scroll>(inner_h).axes(ScrollAxes::Horizontal);

        // Cross-timeline TranslateX (horizontal, eased, discontinuous step jump at 50%) +
        // TranslateY (vertical, reduced_motion_instant = false) + authored Transform(tx=12, scale=1.5, rot=5).
        let card = tx.create();
        tx.edit::<Transform>(card)
            .translate_x(12.0)
            .scale_x(1.5)
            .scale_y(1.5)
            .rotate_deg(5.0);
        write_scroll_animations(
            &mut tx,
            card,
            &[
                ScrollAnimationSpec::new(
                    ScrollDrivenProperty::TranslateX,
                    ScrollTimelineSource::nearest_scroll(true),
                    [
                        KeyframeStop::eased(0.0, 0.0, EasingCurve::EaseIn),
                        KeyframeStop::linear(0.5, 0.0),
                        KeyframeStop::eased(0.5, 100.0, EasingCurve::EaseOut),
                        KeyframeStop::linear(1.0, 200.0),
                    ],
                )
                .reduced_motion_instant(true),
                ScrollAnimationSpec::new(
                    ScrollDrivenProperty::TranslateY,
                    ScrollTimelineSource::nearest_scroll(false),
                    [
                        KeyframeStop::eased(0.0, -0.0, EasingCurve::EaseInOut),
                        KeyframeStop::linear(1.0, -40.0),
                    ],
                )
                .reduced_motion_instant(false),
            ],
        );

        tx.set_children(inner_h, &[card]);
        tx.set_children(outer_v, &[inner_h]);
        tx.set_children(NodeId::ROOT, &[outer_v]);
        tx.commit_into(&mut changes);
    }

    let mut web = WebBackend::new();
    web.register_table_system(MotionWebSystem::new());
    web.commit(&store, &changes).expect("commit");
    let ssr = web.render_ssr(&store);

    // 1. Nested single-axis scrollers emit `overflow-*:clip` (not `hidden`) so CSS `scroll(nearest block)`
    //    traverses past `inner_h` to `outer_v` matching native `find_nearest_scroll_container`.
    assert!(ssr.style_css.contains("overflow-y:auto;overflow-x:clip;"), "{}", ssr.style_css);
    assert!(ssr.style_css.contains("overflow-x:auto;overflow-y:clip;"), "{}", ssr.style_css);

    // 2. Discontinuous equal-offset step jump (`50%{--nv-stx:0px}50%{--nv-stx:100px;animation-timing-function:ease-out}`)
    //    and per-stop easings on BOTH TranslateX and TranslateY are preserved verbatim.
    assert!(
        ssr.style_css.contains("0%{--nv-stx:0px;animation-timing-function:ease-in}50%{--nv-stx:0px}50%{--nv-stx:100px;animation-timing-function:ease-out}100%{--nv-stx:200px}"),
        "step jump and per-stop easing must be preserved: {}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("0%{--nv-sty:0px;animation-timing-function:ease-in-out}100%{--nv-sty:-40px}"),
        "-0.0 must canonicalize to 0px and TranslateY easing must survive: {}",
        ssr.style_css
    );

    // 3. Authored Transform channels are seeded onto `--nv-stx:12px;` and composed without doubling:
    //    `transform:translate(var(--nv-stx),var(--nv-sty)) scale(1.5,1.5) rotate(5deg);`.
    assert!(
        ssr.style_css.contains("--nv-stx:12px;transform:translate(var(--nv-stx),var(--nv-sty)) scale(1.5,1.5) rotate(5deg);"),
        "authored Transform must compose cleanly without doubling: {}",
        ssr.style_css
    );

    // 4. Cross-timeline scroll(nearest inline),scroll(nearest block) with mixed reduced-motion override.
    assert!(
        ssr.style_css.contains("animation-timeline:scroll(nearest inline),scroll(nearest block);"),
        "{}",
        ssr.style_css
    );
    assert!(ssr.style_css.contains("animation-name:none,"), "{}", ssr.style_css);
}

#[test]
fn typed_style_motion_ext_emits_web_ssr_transition_and_spring_css() {
    use nativeview_style::TypedStyle;

    nativeview_motion::register_motion_style_hook();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let color_btn = tx.create();
        let spring_card = tx.create();
        tx.set_children(NodeId::ROOT, &[color_btn, spring_card]);

        TypedStyle::new()
            .transition_colors()
            .duration_ms(200)
            .delay_ms(25)
            .ease_in_out()
            .apply_to_tx(&mut tx, color_btn);

        TypedStyle::new()
            .transition_transform()
            .spring_snappy()
            .apply_to_tx(&mut tx, spring_card);

        tx.commit_into(&mut changes);
    }

    let mut web = WebBackend::new();
    web.register_table_system(MotionWebSystem::new());
    web.commit(&store, &changes).expect("commit");
    let ssr = web.render_ssr(&store);

    assert!(
        ssr.style_css.contains(
            "transition:background-color 200ms ease-in-out 25ms,color 200ms ease-in-out 25ms,border-color 200ms ease-in-out 25ms;"
        ),
        "TypedStyleMotionExt::transition_colors must emit Web CSS transitions: {}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("transition:transform ") && ssr.style_css.contains("linear(0,"),
        "TypedStyleMotionExt::spring_snappy must emit CSS linear() spring easing: {}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("(prefers-reduced-motion:reduce)"),
        "reduced-motion media rule must be emitted: {}",
        ssr.style_css
    );
}

#[test]
fn motion_web_system_compiles_transition_all_transform_colors_and_cubic_bezier() {
    use nativeview_style::TypedStyle;

    // `MotionWebSystem::new()` registers the motion style hook automatically.
    let mut web = WebBackend::new();
    web.register_table_system(MotionWebSystem::new());

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let all_node = tx.create();
        let tf_node = tx.create();
        let color_node = tx.create();
        tx.set_children(NodeId::ROOT, &[all_node, tf_node, color_node]);

        TypedStyle::new()
            .transition_all()
            .duration_ms(300)
            .ease_cubic_bezier(0.22, 1.0, 0.36, 1.0)
            .apply_to_tx(&mut tx, all_node);

        TypedStyle::new()
            .transition_transform()
            .duration_ms(250)
            .ease_cubic_bezier(0.16, 1.0, 0.3, 1.0)
            .apply_to_tx(&mut tx, tf_node);

        TypedStyle::new()
            .transition_colors()
            .duration_ms(180)
            .ease_out()
            .apply_to_tx(&mut tx, color_node);

        tx.commit_into(&mut changes);
    }

    web.commit(&store, &changes).expect("commit");
    let ssr = web.render_ssr(&store);

    assert!(
        ssr.style_css.contains("transition:all 300ms cubic-bezier(0.22,1,0.36,1);"),
        "transition_all with cubic-bezier must be emitted: {}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("transition:transform 250ms cubic-bezier(0.16,1,0.3,1);"),
        "transition_transform with cubic-bezier must be emitted: {}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains(
            "transition:background-color 180ms ease-out,color 180ms ease-out,border-color 180ms ease-out;"
        ),
        "transition_colors must emit background-color, color, border-color: {}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("@media (prefers-reduced-motion:reduce)"),
        "reduced-motion override must be emitted: {}",
        ssr.style_css
    );
}

#[test]
fn filter_transitions_list_both_backdrop_spellings() {
    use crate::write_transition_entry;
    let mut out = String::new();
    write_transition_entry(
        &TransitionSpec::new(TransitionProperty::BackdropFilter, 300).easing(EasingCurve::Linear),
        &mut out,
    );
    assert_eq!(out, "backdrop-filter 300ms linear,-webkit-backdrop-filter 300ms linear");
    out.clear();
    write_transition_entry(&TransitionSpec::new(TransitionProperty::Filter, 250).easing(EasingCurve::EaseOut), &mut out);
    assert_eq!(out, "filter 250ms ease-out");
}
