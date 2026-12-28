//! `module-scroll-physics`: platform overscroll resistance, decay projection, and detent snapping.

use nativeview_docs::{DemoPanel, demo_choice};

use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_gestures::PanConfig;
use nativeview_gestures::view::{Gesture, NodeGestureExt};
use nativeview_interop::traits::ReducedMotion;
use nativeview_interop::traits::reactive::use_trait;
use nativeview_motion::NodeMotionExt;
use nativeview_motion::value::{use_motion_value, with_spring};
use nativeview_reactive::{LocalSignal, create_effect, untrack};
use nativeview_scroll_physics::{
    ComposedScrollBehavior, DetentSnap, ScrollBehavior, ScrollPhysicsProfile, SnapQuery,
    rubber_band_forward, rubber_band_inverse,
};
use nativeview_style::TypedStyle;
use nativeview_tables::CursorKind;
use nativeview_tables::tables::{AriaLive, FlexWrap};
use nativeview_ui::{Button, ButtonSize, ButtonVariant, use_theme};
use nativeview_view::{AnyView, AriaProps, Node, View, component, view};

const DEFAULT_CARD_WIDTH: f32 = 300.0;
const MIN_CARD_WIDTH: f32 = 180.0;

const CHAPTERS: [(&str, &str, ColorRgba); 3] = [
    ("01 · Morning", "Drag left or right, or pull past the edge to feel rubber-band resistance.", ColorRgba::rgb(30, 58, 138)),
    ("02 · Midday", "Release mid-card: decay velocity picks the next detent stop.", ColorRgba::rgb(17, 94, 89)),
    ("03 · Evening", "Switch between Apple, Android, Windows, and Linux boundary rules.", ColorRgba::rgb(88, 28, 135)),
];

fn apply_boundary(profile: ScrollPhysicsProfile, raw: f32, viewport: f32, max_offset: f32) -> f32 {
    if raw < 0.0 {
        if profile.rubber_band_default() {
            rubber_band_forward(raw, viewport)
        } else {
            0.0
        }
    } else if raw > max_offset {
        if profile.rubber_band_default() {
            max_offset + rubber_band_forward(raw - max_offset, viewport)
        } else {
            max_offset
        }
    } else {
        raw
    }
}

fn unwind_boundary(profile: ScrollPhysicsProfile, pos: f32, viewport: f32, max_offset: f32) -> f32 {
    if pos < 0.0 && profile.rubber_band_default() {
        rubber_band_inverse(pos, viewport)
    } else if pos > max_offset && profile.rubber_band_default() {
        max_offset + rubber_band_inverse(pos - max_offset, viewport)
    } else {
        pos.clamp(0.0, max_offset)
    }
}

fn release_velocity(
    profile: ScrollPhysicsProfile,
    raw: f32,
    viewport_w: f32,
    max_off: f32,
    vel_x: f32,
) -> f32 {
    if (0.0..=max_off).contains(&raw) {
        return vel_x;
    }
    if !profile.rubber_band_default() {
        return 0.0;
    }
    let bounded = apply_boundary(profile, raw, viewport_w, max_off);
    let overscroll = if bounded < 0.0 {
        bounded
    } else if bounded > max_off {
        bounded - max_off
    } else {
        0.0
    };
    if overscroll.abs() <= 1e-4 {
        return 0.0;
    }
    // Mirror `ScrollAxis::finish_drag`: never launch further outward past the stretched rubber-band
    // position, and cap inward velocity at `omega * stretch` so rebound cannot overshoot across 0.
    let vel_scroll = -vel_x;
    let clamped_scroll = if overscroll * vel_scroll > 0.0 {
        0.0
    } else {
        let cap = profile.spring_spec().angular_frequency() * overscroll.abs();
        vel_scroll.clamp(-cap, cap)
    };
    -clamped_scroll
}

fn resolve_detent(
    profile: ScrollPhysicsProfile,
    position: f32,
    velocity: f32,
    viewport: f32,
    max_offset: f32,
) -> f32 {
    let stops = [0.0, viewport, max_offset];
    let projected = position + profile.decay_spec().projected_distance(velocity);
    let snap = ComposedScrollBehavior::new().with_snap(DetentSnap::new(&stops));
    snap.snap_target(SnapQuery {
        position,
        velocity,
        projected_position: projected,
        viewport,
        max_offset,
    })
    .unwrap_or_else(|| position.clamp(0.0, max_offset))
}

#[component]
pub fn ChapterStrip(profile: LocalSignal<ScrollPhysicsProfile>) -> impl View {
    let chapter = LocalSignal::new(0_usize);
    let card_w = LocalSignal::new(DEFAULT_CARD_WIDTH);
    let drag_origin = LocalSignal::new(0.0_f32);
    let last_overscroll = LocalSignal::new(None::<(ScrollPhysicsProfile, f32)>);
    let x = use_motion_value(0.0);

    // Clear stale overscroll readout whenever the active preset changes.
    create_effect(move || {
        let _ = profile.get();
        last_overscroll.set(None);
    });

    // Keep track offset aligned when viewport width resizes on compact stages or narrow phones.
    create_effect(move || {
        let w = card_w.get();
        let idx = chapter.peek();
        x.set(-(idx as f32) * w);
    });

    let go_to = move |idx: usize| {
        let clamped = idx.min(CHAPTERS.len() - 1);
        let w = card_w.peek();
        chapter.set(clamped);
        last_overscroll.set(None);
        x.animate(
            with_spring(-(clamped as f32) * w, profile.peek().spring_spec()).with_velocity(0.0),
        );
    };

    let drag = Gesture::pan()
        .config(|_| PanConfig::horizontal())
        .on_begin(move |_| {
            x.cancel();
            let w = card_w.peek();
            let max_off = w * (CHAPTERS.len() - 1) as f32;
            drag_origin.set(unwind_boundary(profile.peek(), -x.get(), w, max_off));
        })
        .on_update(move |pan| {
            let cur_profile = profile.peek();
            let w = card_w.peek();
            let max_off = w * (CHAPTERS.len() - 1) as f32;
            let raw = drag_origin.peek() - pan.translation_x;
            let bounded = apply_boundary(cur_profile, raw, w, max_off);
            let stretch = if bounded < 0.0 {
                -bounded
            } else if bounded > max_off {
                bounded - max_off
            } else {
                0.0
            };
            last_overscroll.set((stretch > 0.5).then_some((cur_profile, stretch)));
            x.set(-bounded);
        })
        .on_end(move |pan| {
            let cur_profile = profile.peek();
            let w = card_w.peek();
            let max_off = w * (CHAPTERS.len() - 1) as f32;
            let raw = drag_origin.peek() - pan.translation_x;
            let pos = raw.clamp(0.0, max_off);
            let launch_vx = release_velocity(cur_profile, raw, w, max_off, pan.velocity_x);
            let target = resolve_detent(cur_profile, pos, -launch_vx, w, max_off);
            let next = ((target / w).round() as usize).min(CHAPTERS.len() - 1);
            chapter.set(next);
            last_overscroll.set(None);
            x.animate(
                with_spring(-(next as f32) * w, cur_profile.spring_spec()).with_velocity(launch_vx),
            );
        })
        .on_cancel(move |_| go_to(chapter.peek()));

    let cards: Vec<AnyView> = CHAPTERS
        .iter()
        .enumerate()
        .map(|(idx, &(title, body, bg))| {
            AnyView::new(view! {
                Node(
                    test_id: format!("scroll-card-{idx}"),
                    style: move || TypedStyle::col()
                        .width_px(card_w.get())
                        .height_px(148.0)
                        .flex_shrink(0.0)
                        .padding(18.0)
                        .justify_content(FlexJustify::SpaceBetween)
                        .background(bg),
                ) {
                    Text(
                        title,
                        style: TypedStyle::new()
                            .font_size(16.0)
                            .font_weight(600)
                            .color(ColorRgba::rgb(248, 250, 252)),
                    )
                    Text(
                        body,
                        style: TypedStyle::new()
                            .font_size(13.0)
                            .color(ColorRgba::rgba(226, 232, 240, 230)),
                    )
                }
            })
        })
        .collect();

    let viewport = Node::new()
        .test_id("scroll-viewport")
        .gesture(drag)
        .on_resize(move |cx| {
            let width = cx.event().width();
            if width.is_finite() && width >= MIN_CARD_WIDTH {
                card_w.set_if_changed(width.min(DEFAULT_CARD_WIDTH));
            }
        })
        .style(
            TypedStyle::new()
                .position_relative()
                .width_px(DEFAULT_CARD_WIDTH)
                .max_width_pct(100.0)
                .height_px(148.0)
                .radius(14.0)
                .overflow_clip()
                .cursor(CursorKind::Grab),
        )
        .child(view! {
            Node(
                test_id: "scroll-track",
                motion_x: x,
                style: move || TypedStyle::row()
                    .width_px(card_w.get() * CHAPTERS.len() as f32)
                    .height_px(148.0),
            ) {
                {cards}
            }
        });

    view! {
        Node(style: TypedStyle::col().width_px(DEFAULT_CARD_WIDTH).max_width_pct(100.0).gap(12.0)) {
            {viewport}
            Node(
                style: TypedStyle::row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .flex_wrap(FlexWrap::Wrap)
                    .gap(6.0),
            ) {
                Node(style: TypedStyle::row().align_items(FlexAlign::Center).gap(6.0)) {
                    Button(
                        label: "Prev",
                        test_id: "scroll-prev",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Secondary,
                        disabled: move || chapter.get() == 0,
                        on_press: move |()| go_to(chapter.peek().saturating_sub(1)),
                    )
                    Button(
                        label: "Next",
                        test_id: "scroll-next",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Secondary,
                        disabled: move || chapter.get() + 1 >= CHAPTERS.len(),
                        on_press: move |()| go_to(chapter.peek() + 1),
                    )
                }
                Button(
                    label: "Pull edge",
                    test_id: "scroll-pull-edge",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Primary,
                    on_press: move |()| {
                        let cur_profile = profile.peek();
                        let w = card_w.peek();
                        let max_off = w * (CHAPTERS.len() - 1) as f32;
                        let at_trailing = chapter.peek() + 1 >= CHAPTERS.len();
                        let (rest_chapter, raw_pull, rest_offset) = if at_trailing {
                            (CHAPTERS.len() - 1, max_off + 120.0, max_off)
                        } else {
                            (0, -120.0, 0.0)
                        };
                        chapter.set(rest_chapter);
                        let bounded = apply_boundary(cur_profile, raw_pull, w, max_off);
                        let stretch = (bounded - rest_offset).abs();
                        let reduced = untrack(use_trait::<ReducedMotion>);
                        if reduced {
                            last_overscroll.set(None);
                            x.set(-rest_offset);
                        } else {
                            last_overscroll.set((stretch > 0.5).then_some((cur_profile, stretch)));
                            x.set(-bounded);
                            x.animate(
                                with_spring(-rest_offset, cur_profile.spring_spec())
                                    .with_velocity(0.0),
                            );
                        }
                    },
                )
            }
            Text(
                move || {
                    let p = profile.get();
                    let mode = if p.rubber_band_default() { "rubber-band" } else { "hard clamp" };
                    let stretch = last_overscroll
                        .get()
                        .filter(|&(rec_profile, _)| rec_profile == p && p.rubber_band_default())
                        .map_or(0.0, |(_, px)| px);
                    if stretch > 0.5 {
                        format!(
                            "Chapter {} of 3 · {mode} stretched {:.0} px (wheel {:.0} px/line)",
                            chapter.get() + 1,
                            stretch,
                            p.px_per_line(),
                        )
                    } else {
                        format!(
                            "Chapter {} of 3 · {mode} · wheel {:.0} px/line",
                            chapter.get() + 1,
                            p.px_per_line(),
                        )
                    }
                },
                test_id: "scroll-status",
                aria: AriaProps::new().live(AriaLive::Polite),
                style: move || TypedStyle::new()
                    .font_size(13.0)
                    .tabular_nums()
                    .color(use_theme().text.secondary),
            )
        }
    }
}
// endregion: demo

const PROFILES: [(ScrollPhysicsProfile, &str, &str); 4] = [
    (ScrollPhysicsProfile::Apple, "apple", "Apple"),
    (ScrollPhysicsProfile::Android, "android", "Android"),
    (ScrollPhysicsProfile::Windows, "windows", "Windows"),
    (ScrollPhysicsProfile::Linux, "linux", "Linux"),
];

pub(super) fn source() -> &'static str {
    region(include_str!("scroll_physics.rs"), "demo")
}

#[component]
pub fn ModuleScrollPhysicsDemo() -> impl View {
    let profile = LocalSignal::new(ScrollPhysicsProfile::Apple);
    DemoPanel::new("pg-mod-scroll-physics-root")
        .control(demo_choice(
            "pg-mod-scroll-physics-profile",
            "Preset",
            &PROFILES,
            move || profile.get(),
            move |p| profile.set(p),
        ))
        .demo(ChapterStrip::new(profile))
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apple_rubber_bands_past_edge_while_windows_clamps_hard() {
        let apple = apply_boundary(ScrollPhysicsProfile::Apple, -120.0, 300.0, 600.0);
        assert!(apple < -40.0 && apple > -120.0, "apple stretches asymptotically: {apple}");
        let unwound = unwind_boundary(ScrollPhysicsProfile::Apple, apple, 300.0, 600.0);
        assert!((unwound - (-120.0)).abs() < 0.1, "rubber_band_inverse round-trips: {unwound}");
        let trailing = apply_boundary(ScrollPhysicsProfile::Apple, 720.0, 300.0, 600.0);
        assert!(trailing > 640.0 && trailing < 720.0, "trailing edge stretches: {trailing}");
        assert_eq!(apply_boundary(ScrollPhysicsProfile::Windows, -120.0, 300.0, 600.0), 0.0);
        assert_eq!(resolve_detent(ScrollPhysicsProfile::Apple, 40.0, 450.0, 300.0, 600.0), 300.0);
        assert_eq!(resolve_detent(ScrollPhysicsProfile::Apple, 40.0, 900.0, 300.0, 600.0), 600.0);

        // Overscroll release velocity mirrors `ScrollAxis::finish_drag`:
        // outward flicks zero out; inward flicks clamp to `omega * stretch`.
        let lead_stretch = -apple;
        let omega = ScrollPhysicsProfile::Apple.spring_spec().angular_frequency();
        let lead_cap = omega * lead_stretch;
        assert_eq!(release_velocity(ScrollPhysicsProfile::Apple, -120.0, 300.0, 600.0, 800.0), 0.0);
        assert!(
            (release_velocity(ScrollPhysicsProfile::Apple, -120.0, 300.0, 600.0, -5000.0) + lead_cap).abs() < 1e-2,
            "inward leading velocity clamps to -omega * stretch",
        );
        let trail_cap = omega * (trailing - 600.0);
        assert_eq!(release_velocity(ScrollPhysicsProfile::Apple, 720.0, 300.0, 600.0, -800.0), 0.0);
        assert!(
            (release_velocity(ScrollPhysicsProfile::Apple, 720.0, 300.0, 600.0, 5000.0) - trail_cap).abs() < 1e-2,
            "inward trailing velocity clamps to +omega * stretch",
        );
        assert_eq!(release_velocity(ScrollPhysicsProfile::Windows, -120.0, 300.0, 600.0, -500.0), 0.0);
        assert_eq!(release_velocity(ScrollPhysicsProfile::Apple, 150.0, 300.0, 600.0, -420.0), -420.0);
    }
}
