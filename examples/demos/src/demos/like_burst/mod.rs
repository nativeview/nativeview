//! Instagram-style Double-Tap Like Burst showcase (`/demos/like-burst`).
//!
//! Double-tapping anywhere on the Reel canvas pops a tilted gradient heart above the touch point,
//! hangs briefly at apex, and flies along a curved arc directly into the right action-rail Like
//! button using `nativeview_motion::use_target_flight` and `target_flight_overlay`.

pub mod artwork;
mod chrome;
#[cfg(test)]
mod tests;

use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_gestures::NodeGestureExt;
use nativeview_haptics::{ImpactStyle, use_haptics};
use nativeview_motion::value::{use_motion_value, with_sequence, with_spring, with_timing};
use nativeview_motion::{
    EasingCurve, FlightLaunch, FlightPoint, SpringSpec, TargetFlightPool, TargetFlightSpec,
    target_flight_overlay, use_target_flight,
};
use nativeview_reactive::{
    LocalSignal, SharedSignal, create_effect, untrack, use_shared_signal,
};
use nativeview_style::TypedStyle;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::{
    AriaLive, AriaRole, BoxShadow, Interaction, Overflow, PointerEvents, UserSelect,
};
use nativeview_ui::parts::LayoutRect;
use nativeview_ui::use_theme;
use nativeview_view::{
    AnyView, AriaProps, IntoAnyView, Match, Node, Text, table_fn, use_node_rect, use_node_ref,
    use_safe_area_insets,
};

use artwork::{REEL_COUNT, REELS, hero_heart_view, poster_artwork_view, preview_artwork};
use chrome::{
    COMPACT_RAIL_ICON_PX, HERO_HEART_PX, RAIL_ICON_PX, build_action_rail, build_creator_block,
    build_top_bar, focus_ring, is_reduced_motion,
};

const POOL_CAPACITY: usize = 12;
const COMPACT_HEIGHT_THRESHOLD: f32 = 470.0;
const FALLBACK_ORIGIN: FlightPoint = FlightPoint::new(195.0, 340.0);
const FALLBACK_TARGET: FlightPoint = FlightPoint::new(352.0, 492.0);

#[inline]
pub(super) fn is_compact_stage(rect: Option<LayoutRect>) -> bool {
    rect.is_some_and(|r| r.is_finite() && r.height > 1.0 && r.height < COMPACT_HEIGHT_THRESHOLD)
}

#[inline]
pub(super) fn is_phone_fill(rect: Option<LayoutRect>) -> bool {
    rect.is_some_and(|r| {
        r.is_finite() && r.width > 1.0 && r.width <= 460.0 && r.height >= COMPACT_HEIGHT_THRESHOLD
    })
}

pub(super) fn build_flight_launch(
    tap_surface: Option<FlightPoint>,
    overlay_rect: Option<LayoutRect>,
    like_rect: Option<LayoutRect>,
    spec: TargetFlightSpec,
    compact: bool,
    reduced: bool,
) -> FlightLaunch {
    let icon_px = if compact { COMPACT_RAIL_ICON_PX } else { RAIL_ICON_PX };
    let hero_px = if compact { 70.0 } else { HERO_HEART_PX };
    let end_scale = (icon_px / hero_px).clamp(0.15, 0.6);

    let measured = overlay_rect
        .filter(|r| r.is_finite() && r.width > 1.0 && r.height > 1.0)
        .zip(like_rect.filter(|r| r.is_finite() && r.width > 1.0 && r.height > 1.0));

    let mut launch = if let Some((or, lr)) = measured {
        let origin_surf = tap_surface
            .filter(|p| p.is_finite())
            .unwrap_or_else(|| FlightPoint::new(or.x + or.width * 0.5, or.y + or.height * 0.48));
        let mut l = FlightLaunch::from_surface_rects(
            origin_surf,
            (or.x, or.y, or.width, or.height),
            (lr.x, lr.y, lr.width, lr.height),
        );
        // Softly clamp overlay-local origin inside safe margins so edge double-taps stay fully
        // unclipped inside `overflow: hidden` phone frames while still popping near the touch.
        let margin_x = (hero_px * 0.48).min(or.width * 0.28);
        let margin_top = (spec.lift_px + hero_px * 0.48).min(or.height * 0.34);
        let margin_bot = (hero_px * 0.48).min(or.height * 0.25);
        l.origin.x = l.origin.x.clamp(margin_x, (or.width - margin_x).max(margin_x));
        l.origin.y = l.origin.y.clamp(margin_top, (or.height - margin_bot).max(margin_top));
        l
    } else {
        FlightLaunch::new(
            tap_surface.filter(|p| p.is_finite()).unwrap_or(FALLBACK_ORIGIN),
            FALLBACK_TARGET,
        )
    }
    .with_end_scale(end_scale);

    // Only set explicit reduced_motion when true; leave `None` otherwise so live
    // `MotionPreference::Reduce` flips settle in-flight hearts immediately.
    if reduced {
        launch = launch.with_reduced_motion(true);
    }
    launch
}

/// Compact static gallery preview for the Double-Tap Like Burst demo.
#[must_use]
pub fn preview() -> AnyView {
    preview_artwork()
}

/// Full interactive Double-Tap Like Burst Reel showcase.
#[must_use]
pub fn view() -> AnyView {
    let (stage_ref, reel_ref, like_ref) = (use_node_ref(), use_node_ref(), use_node_ref());
    let (stage_rect, overlay_rect, like_rect) = (
        use_node_rect(stage_ref),
        use_node_rect(reel_ref),
        use_node_rect(like_ref),
    );
    let compact = move || is_compact_stage(stage_rect.get());

    let active_reel = LocalSignal::new(0usize);
    let liked = LocalSignal::new([false; REEL_COUNT]);
    let reposted = LocalSignal::new([false; REEL_COUNT]);
    let bookmarked = LocalSignal::new([false; REEL_COUNT]);
    let announcement = LocalSignal::new(String::new());

    let arrival_shared = SharedSignal::new(None::<(usize, u64)>);
    let arrival_handle = use_shared_signal(&arrival_shared);
    let action_gen = Arc::new(AtomicU64::new(0));
    let last_manual_unlike_gen =
        Arc::new([AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)]);

    let flight_spec = TargetFlightSpec::pop_and_fly();
    let pool: TargetFlightPool = use_target_flight(POOL_CAPACITY, flight_spec);
    let pool_values = pool.values();
    let haptics = use_haptics();

    let like_scale = use_motion_value(1.0_f32);
    let comment_scale = use_motion_value(1.0_f32);
    let repost_scale = use_motion_value(1.0_f32);
    let share_scale = use_motion_value(1.0_f32);
    let bookmark_scale = use_motion_value(1.0_f32);
    let more_scale = use_motion_value(1.0_f32);

    // Millisecond-locked arrival handoff: flips Like state and bounces the Like button only when
    // no newer manual unlike superseded this flight, and only announces/pulses/fires haptic when
    // the reel is still active.
    let last_handled_gen = Cell::new(0u64);
    let unlike_gens_for_effect = Arc::clone(&last_manual_unlike_gen);
    let haptics_for_arrive = haptics.clone();
    create_effect(move || {
        let Some((reel_idx, flight_gen)) = arrival_handle.get() else {
            return;
        };
        if flight_gen <= last_handled_gen.get() || reel_idx >= REEL_COUNT {
            return;
        }
        last_handled_gen.set(flight_gen);
        if flight_gen <= unlike_gens_for_effect[reel_idx].load(Ordering::Acquire) {
            return;
        }
        let is_active = untrack(|| active_reel.get()) == reel_idx;
        let mut states = untrack(|| liked.get());
        if !states[reel_idx] {
            states[reel_idx] = true;
            liked.set(states);
            if is_active {
                announcement.set("Liked".to_owned());
            }
        }
        if is_active {
            if !untrack(|| is_reduced_motion(pool_values)) {
                like_scale.animate(with_sequence([
                    with_timing(1.24, 85, EasingCurve::EaseOut),
                    with_spring(1.0, SpringSpec::bouncy()),
                ]));
            }
            haptics_for_arrive.impact(ImpactStyle::Medium);
        }
    });

    let launch_heart = {
        let (pool, action_gen, arrival_shared, haptics) = (
            pool.clone(),
            Arc::clone(&action_gen),
            arrival_shared.clone(),
            haptics.clone(),
        );
        move |tap_surface: Option<FlightPoint>| {
            let reel_idx = untrack(|| active_reel.get());
            let launch = build_flight_launch(
                tap_surface,
                untrack(|| overlay_rect.get()),
                untrack(|| like_rect.get()),
                flight_spec,
                untrack(compact),
                is_reduced_motion(pool.values()),
            );
            let flight_gen = action_gen.fetch_add(1, Ordering::AcqRel) + 1;
            haptics.impact(ImpactStyle::Light);
            let arrival_tx = arrival_shared.clone();
            pool.launch_with_on_arrive(launch, move |finished| {
                if finished {
                    arrival_tx.set(Some((reel_idx, flight_gen)));
                }
            });
        }
    };

    let toggle_like = {
        let (action_gen, unlike_gens, haptics) = (
            Arc::clone(&action_gen),
            Arc::clone(&last_manual_unlike_gen),
            haptics.clone(),
        );
        move |from_keyboard: bool| {
            let reel_idx = untrack(|| active_reel.get());
            let toggle_gen = action_gen.fetch_add(1, Ordering::AcqRel) + 1;
            let mut states = untrack(|| liked.get());
            let next = !states[reel_idx];
            states[reel_idx] = next;
            liked.set(states);

            let reduced = is_reduced_motion(pool_values);
            if next {
                announcement.set("Liked".to_owned());
                if from_keyboard {
                    haptics.impact(ImpactStyle::Medium);
                }
                if reduced {
                    like_scale.set(1.0);
                } else {
                    like_scale.animate(with_sequence([
                        with_timing(0.72, 65, EasingCurve::EaseOut),
                        with_timing(1.22, 90, EasingCurve::EaseOut),
                        with_spring(1.0, SpringSpec::bouncy()),
                    ]));
                }
            } else {
                unlike_gens[reel_idx].store(toggle_gen, Ordering::Release);
                announcement.set("Removed like".to_owned());
                if from_keyboard {
                    haptics.selection();
                }
                if reduced {
                    like_scale.set(1.0);
                } else {
                    like_scale.animate(with_sequence([
                        with_timing(0.78, 70, EasingCurve::EaseOut),
                        with_spring(1.0, SpringSpec::snappy()),
                    ]));
                }
            }
        }
    };

    let switch_reel = {
        let (pool, haptics) = (pool.clone(), haptics.clone());
        move |delta: isize, fire_haptic: bool| {
            let cur = untrack(|| active_reel.get());
            let next = (cur as isize + delta).rem_euclid(REEL_COUNT as isize) as usize;
            active_reel.set(next);
            pool.reset();
            like_scale.set(1.0);
            announcement.set(REELS[next].title.to_owned());
            if fire_haptic {
                haptics.selection();
            }
        }
    };

    let (launch_for_tap, launch_for_key) = (launch_heart.clone(), launch_heart);
    let (switch_prev, switch_next, switch_key) =
        (switch_reel.clone(), switch_reel.clone(), switch_reel);

    let media_surface = Node::new()
        .test_id("like-burst-media")
        .aria(AriaProps::new().role(AriaRole::Region).label("Double-tap to like reel"))
        .with(table_fn(|tx, id| {
            tx.edit::<Interaction>(id).focusable(true).tab_index(Some(0));
        }))
        .on_double_tap(move |ev| launch_for_tap(Some(FlightPoint::new(ev.common.x, ev.common.y))))
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let ev = cx.event();
            if ev.in_text_input() || ev.is_composing() || ev.meta() || ev.ctrl() || ev.alt() {
                return;
            }
            match ev.key() {
                "l" | "L" => {
                    cx.stop_propagation();
                    cx.prevent_default();
                    launch_for_key(None);
                }
                "ArrowLeft" => {
                    cx.stop_propagation();
                    cx.prevent_default();
                    switch_key(-1, true);
                }
                "ArrowRight" => {
                    cx.stop_propagation();
                    cx.prevent_default();
                    switch_key(1, true);
                }
                _ => {}
            }
        })
        .style(move || {
            let phone_fill = is_phone_fill(stage_rect.get());
            let r = if compact() { 20.0 } else { 28.0 };
            let s = TypedStyle::col()
                .position_absolute()
                .inset_top_px(0.0)
                .inset_right_px(0.0)
                .inset_bottom_px(0.0)
                .inset_left_px(0.0)
                .justify_content(FlexJustify::Center)
                .align_items(FlexAlign::Center)
                .cursor(CursorKind::Pointer)
                .user_select(UserSelect::None)
                .z_index(1);
            focus_ring(if phone_fill { s } else { s.radius(r).overflow(Overflow::Hidden) })
        })
        .child(
            // Aspect-matched poster (`360:380`) so all 3 pure-vector scenes fill their viewBox
            // cleanly with zero top/bottom or side gaps across Phone, Square, Wide, and Compact.
            Node::new()
                .test_id("like-burst-poster")
                .style(
                    TypedStyle::new()
                        .position_relative()
                        .width_pct(100.0)
                        .aspect_ratio(360.0 / 380.0)
                        .max_height_pct(100.0)
                        .flex_shrink(0.0)
                        .overflow(Overflow::Hidden)
                        .pointer_events(PointerEvents::None),
                )
                .child(Match::new(move || active_reel.get(), |idx| poster_artwork_view(*idx))),
        )
        .child(
            Node::new().style(
                TypedStyle::new()
                    .position_absolute()
                    .inset_right_px(0.0)
                    .inset_bottom_px(0.0)
                    .inset_left_px(0.0)
                    .height_pct(42.0)
                    .linear_gradient(
                        180.0,
                        vec![
                            GradientStop::new(0.0, ColorRgba::rgba(0x00, 0x00, 0x00, 0x00)),
                            GradientStop::new(0.55, ColorRgba::rgba(0x00, 0x00, 0x00, 0x7A)),
                            GradientStop::new(1.0, ColorRgba::rgba(0x00, 0x00, 0x00, 0xDC)),
                        ],
                    )
                    .pointer_events(PointerEvents::None),
            ),
        );

    let top_bar = build_top_bar(
        compact,
        haptics.clone(),
        move || switch_prev(-1, false),
        move || switch_next(1, false),
    );
    let creator_block = build_creator_block(active_reel, compact);
    let action_rail = build_action_rail(
        active_reel,
        liked,
        reposted,
        bookmarked,
        announcement,
        like_ref,
        compact,
        haptics,
        [like_scale, comment_scale, repost_scale, share_scale, bookmark_scale, more_scale],
        toggle_like,
    );

    let bottom_row = Node::new()
        .style(move || {
            let insets = use_safe_area_insets();
            let c = compact();
            TypedStyle::row()
                .position_relative()
                .width_pct(100.0)
                .align_items(FlexAlign::FlexEnd)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(if c { 8.0 } else { 14.0 })
                .padding_x(if c { 10.0 } else { 16.0 })
                .padding_bottom(if c { 8.0 } else { 20.0 + insets.bottom })
                .pointer_events(PointerEvents::None)
                .z_index(10)
        })
        .children((creator_block, action_rail));

    let live_region = Node::new()
        .test_id("like-burst-live-region")
        .aria(AriaProps::new().role(AriaRole::Status).live(AriaLive::Polite))
        .style(
            TypedStyle::new()
                .position_absolute()
                .width_px(1.0)
                .height_px(1.0)
                .overflow(Overflow::Hidden)
                .opacity(0.0)
                .pointer_events(PointerEvents::None),
        )
        .child(Text(move || announcement.get()));

    let flight_overlay =
        target_flight_overlay(&pool, HERO_HEART_PX, HERO_HEART_PX, |_| hero_heart_view(compact))
            .test_id("like-burst-flight-overlay");

    let reel_container = Node::new()
        .test_id("like-burst-reel")
        .node_ref(reel_ref)
        .style(move || {
            let rect = stage_rect.get().filter(|r| r.is_finite() && r.width > 1.0 && r.height > 1.0);
            let phone_fill = is_phone_fill(rect);
            let c = is_compact_stage(rect);
            let theme = use_theme();
            let base = TypedStyle::col()
                .position_relative()
                .justify_content(FlexJustify::SpaceBetween)
                .bg(ColorRgba::BLACK)
                .overflow(Overflow::Visible);

            if phone_fill {
                base.width_pct(100.0).height_pct(100.0)
            } else if let Some(r) = rect {
                let (card_w, card_h, rad) = if c {
                    let h = (r.height - 12.0).max(220.0);
                    let w = (h * 0.66).clamp(184.0, 260.0).min((r.width - 16.0).max(180.0));
                    (w, h, 20.0)
                } else {
                    let h = (r.height - 28.0).clamp(320.0, 740.0).min((r.height - 12.0).max(220.0));
                    let w = (h * 0.59).clamp(260.0, 390.0).min((r.width - 28.0).max(240.0));
                    (w, h, 28.0)
                };
                let rim = if theme.is_dark() {
                    ColorRgba::rgba(0xFF, 0xFF, 0xFF, 0x1A)
                } else {
                    ColorRgba::rgba(0x0F, 0x17, 0x2A, 0x18)
                };
                let shadow =
                    ColorRgba::rgba(0x00, 0x00, 0x00, if theme.is_dark() { 0x80 } else { 0x38 });
                base.width_px(card_w)
                    .height_px(card_h)
                    .radius(rad)
                    .border(1.0, rim)
                    .box_shadows([BoxShadow::new(0.0, 20.0, 48.0, shadow.into())])
            } else {
                base.width_pct(100.0).max_width_px(390.0).height_pct(100.0)
            }
        })
        .children((media_surface, top_bar, bottom_row, live_region, flight_overlay));

    Node::new()
        .test_id("like-burst-stage")
        .node_ref(stage_ref)
        .style(move || {
            let phone_fill = is_phone_fill(stage_rect.get());
            let theme = use_theme();
            let bg = if phone_fill {
                ColorRgba::BLACK
            } else if theme.is_dark() {
                ColorRgba::rgb(0x0A, 0x0C, 0x10)
            } else {
                theme.surface.subtle
            };
            TypedStyle::col()
                .width_pct(100.0)
                .height_pct(100.0)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .bg(bg)
                .overflow(Overflow::Hidden)
        })
        .child(reel_container)
        .into_any_view()
}
