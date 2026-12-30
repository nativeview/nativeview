//! Reel top chrome, creator block, and right vertical action rail for `/demos/like-burst`.

use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_haptics::{ImpactStyle, NodeHapticExt, PressHaptic, ViewHaptics};
use nativeview_motion::value::{MotionValue, with_sequence, with_spring, with_timing};
use nativeview_motion::{EasingCurve, MotionPreference, MotionValues, NodeMotionExt, SpringSpec};
use nativeview_reactive::{LocalSignal, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::tables::{
    AriaRole, AriaTriState, Display, Interaction, Overflow, PointerEvents, TextOverflow,
    UserSelect, WhiteSpace,
};
use nativeview_ui::parts::{ReducedMotion, use_trait};
use nativeview_ui::{Icon, IconSize, IconSource};
use nativeview_view::{AriaProps, Node, NodeRef, Prop, Text, table_fn, use_safe_area_insets};

use super::artwork::{
    REEL_COUNT, REELS, bookmark_filled_icon, bookmark_outline_icon, chevron_left_icon,
    comment_icon, gradient_heart_icon, more_icon, plus_icon, repost_icon, share_icon,
    stroked_heart_icon,
};

pub(super) const HERO_HEART_PX: f32 = 104.0;
pub(super) const RAIL_ICON_PX: f32 = 28.0;
pub(super) const COMPACT_RAIL_ICON_PX: f32 = 20.0;

const FOCUS_RING_COLOR: ColorRgba = ColorRgba::rgb(0xF6, 0x2B, 0x66);
const REPOST_EMERALD: ColorRgba = ColorRgba::rgb(0x22, 0xC5, 0x5E);
const BOOKMARK_AMBER: ColorRgba = ColorRgba::rgb(0xFB, 0xBF, 0x24);

#[inline]
pub(super) fn is_reduced_motion(values: MotionValues) -> bool {
    use_trait::<ReducedMotion>()
        || values.with_arena_ref(|a| a.preference()) == MotionPreference::Reduce
}

#[inline]
pub(super) fn focus_ring(style: TypedStyle) -> TypedStyle {
    style.on_focus_visible_with(|f| {
        f.outline_width(2.0).outline_color(FOCUS_RING_COLOR).outline_offset(2.0)
    })
}

pub(super) fn pulse_icon(scale: MotionValue<f32>, peak: f32) {
    if is_reduced_motion(scale.values()) {
        scale.set(1.0);
        return;
    }
    scale.animate(with_sequence([
        with_timing(peak, 75, EasingCurve::EaseOut),
        with_spring(1.0, SpringSpec::bouncy()),
    ]));
}

/// Interactive circular chrome button. Pointer press fires the declarative `.haptic(...)` lane
/// pre-dispatch (zero duplicate haptics), while keyboard `Enter`/`Space` passes `from_keyboard =
/// true` so callers can trigger an imperative haptic once.
pub(super) fn circle_button(
    test_id: &'static str,
    label: &'static str,
    size_px: impl Fn() -> f32 + Copy + 'static,
    haptic: Prop<PressHaptic>,
    pressed: Option<Box<dyn Fn() -> bool>>,
    on_activate: impl Fn(bool) + 'static,
) -> Node {
    let on_activate = Rc::new(on_activate);
    let (on_press_cb, on_key_cb) = (Rc::clone(&on_activate), Rc::clone(&on_activate));
    let mut aria = AriaProps::new().role(AriaRole::Button).label(label);
    if let Some(p) = pressed {
        aria = aria.pressed(move || Some(AriaTriState::from(p())));
    }
    Node::new()
        .test_id(test_id)
        .aria(aria)
        .with(table_fn(|tx, id| {
            tx.edit::<Interaction>(id).focusable(true).tab_index(Some(0));
        }))
        .haptic(haptic)
        .on_pointer(InteractionEvent::PointerDown, |cx| cx.stop_propagation())
        .on_press(move |cx| {
            cx.stop_propagation();
            on_press_cb(false);
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let ev = cx.event();
            if !ev.is_composing()
                && !ev.meta()
                && !ev.ctrl()
                && !ev.alt()
                && matches!(ev.key(), "Enter" | " " | "Spacebar")
            {
                cx.stop_propagation();
                cx.prevent_default();
                on_key_cb(true);
            }
        })
        .style(move || {
            let sz = size_px();
            focus_ring(
                TypedStyle::row()
                    .width_px(sz)
                    .height_px(sz)
                    .radius(sz * 0.5)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
                    .cursor(CursorKind::Pointer)
                    .user_select(UserSelect::None)
                    .pointer_events(PointerEvents::Auto)
                    .on_hover_with(|p| p.bg(ColorRgba::rgba(0xFF, 0xFF, 0xFF, 0x18))),
            )
        })
}

fn pinned_icon(
    icon: impl Fn() -> IconSource + 'static,
    px: impl Fn() -> f32 + Copy + 'static,
    tint: impl Fn() -> Option<ColorRgba> + 'static,
) -> impl nativeview_view::View {
    Icon::new(icon)
        .size(IconSize::Px(RAIL_ICON_PX))
        .tint(tint)
        .nv_style(move || {
            let sz = px();
            TypedStyle::new()
                .width_px(sz)
                .height_px(sz)
                .pointer_events(PointerEvents::None)
        })
}

struct RailBtnSpec {
    test_id: &'static str,
    label: &'static str,
    icon: IconSource,
    tint: Option<ColorRgba>,
    scale: MotionValue<f32>,
    peak: f32,
}

fn static_rail_btn(
    spec: RailBtnSpec,
    px: impl Fn() -> f32 + Copy + 'static,
    btn_px: impl Fn() -> f32 + Copy + 'static,
    haptics: ViewHaptics,
    hide_when_compact: Option<Box<dyn Fn() -> bool>>,
) -> Node {
    let RailBtnSpec {
        test_id,
        label,
        icon,
        tint,
        scale,
        peak,
    } = spec;
    let icon_view = pinned_icon(move || icon.clone(), px, move || tint);
    let btn = circle_button(
        test_id,
        label,
        btn_px,
        Prop::Static(PressHaptic::Selection),
        None,
        move |from_key| {
            pulse_icon(scale, peak);
            if from_key {
                haptics.selection();
            }
        },
    )
    .child(
        Node::new()
            .style(TypedStyle::new().pointer_events(PointerEvents::None))
            .motion_scale(scale)
            .child(icon_view),
    );

    if let Some(hidden) = hide_when_compact {
        Node::new()
            .style(move || {
                if hidden() {
                    TypedStyle::new().display(Display::None)
                } else {
                    TypedStyle::new()
                }
            })
            .child(btn)
    } else {
        btn
    }
}

pub(super) fn build_top_bar(
    compact: impl Fn() -> bool + Copy + 'static,
    haptics: ViewHaptics,
    on_prev: impl Fn() + 'static,
    on_next: impl Fn() + 'static,
) -> Node {
    let btn_sz = move || if compact() { 32.0 } else { 40.0 };
    let icon_sz = move || if compact() { 18.0 } else { 22.0 };
    let (h1, h2) = (haptics.clone(), haptics);
    let prev = circle_button(
        "like-burst-prev-reel",
        "Previous reel",
        btn_sz,
        Prop::Static(PressHaptic::Selection),
        None,
        move |from_key| {
            on_prev();
            if from_key {
                h1.selection();
            }
        },
    )
    .child(pinned_icon(
        chevron_left_icon,
        icon_sz,
        || Some(ColorRgba::WHITE),
    ));
    let next = circle_button(
        "like-burst-next-reel",
        "Next reel",
        btn_sz,
        Prop::Static(PressHaptic::Selection),
        None,
        move |from_key| {
            on_next();
            if from_key {
                h2.selection();
            }
        },
    )
    .child(pinned_icon(plus_icon, icon_sz, || Some(ColorRgba::WHITE)));

    Node::new()
        .test_id("like-burst-top-bar")
        .style(move || {
            let insets = use_safe_area_insets();
            let c = compact();
            TypedStyle::row()
                .position_relative()
                .width_pct(100.0)
                .justify_content(FlexJustify::SpaceBetween)
                .align_items(FlexAlign::Center)
                .padding_top(if c { 6.0 } else { 16.0 + insets.top })
                .padding_x(if c { 8.0 } else { 14.0 })
                .pointer_events(PointerEvents::None)
                .z_index(10)
        })
        .children((prev, next))
}

pub(super) fn build_creator_block(
    active_reel: LocalSignal<usize>,
    compact: impl Fn() -> bool + Copy + 'static,
) -> Node {
    Node::new()
        .test_id("like-burst-creator")
        .style(move || {
            TypedStyle::col()
                .flex_grow(1.0)
                .min_width_px(0.0)
                .overflow(Overflow::Hidden)
                .gap(if compact() { 2.0 } else { 6.0 })
                .padding_bottom(if compact() { 0.0 } else { 4.0 })
                .pointer_events(PointerEvents::None)
        })
        .children((
            Node::new()
                .style(move || {
                    TypedStyle::row()
                        .min_width_px(0.0)
                        .overflow(Overflow::Hidden)
                        .align_items(FlexAlign::Center)
                        .gap(if compact() { 6.0 } else { 9.0 })
                })
                .children((
                    Node::new()
                        .style(move || {
                            let sz = if compact() { 22.0 } else { 32.0 };
                            TypedStyle::row()
                                .width_px(sz)
                                .height_px(sz)
                                .radius(sz * 0.5)
                                .bg(REELS[active_reel.get()].avatar_bg)
                                .border(1.0, ColorRgba::rgba(0xFF, 0xFF, 0xFF, 0x36))
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::Center)
                                .flex_shrink(0.0)
                        })
                        .child(Text(move || REELS[active_reel.get()].monogram).style(move || {
                            TypedStyle::new()
                                .font_size(if compact() { 9.5 } else { 12.0 })
                                .font_weight(600)
                                .color(ColorRgba::WHITE)
                        })),
                    Node::new()
                        .style(
                            TypedStyle::col()
                                .flex_grow(1.0)
                                .min_width_px(0.0)
                                .overflow(Overflow::Hidden)
                                .gap(1.0),
                        )
                        .children((
                            Text(move || REELS[active_reel.get()].handle).style(move || {
                                TypedStyle::new()
                                    .font_size(if compact() { 11.5 } else { 14.0 })
                                    .font_weight(600)
                                    .color(ColorRgba::WHITE)
                                    .white_space(WhiteSpace::NoWrap)
                                    .max_lines(1)
                                    .overflow(Overflow::Hidden)
                                    .text_overflow(TextOverflow::Ellipsis)
                            }),
                            Text(move || format!("♪ {}", REELS[active_reel.get()].audio)).style(
                                move || {
                                    let base = TypedStyle::new()
                                        .font_size(11.5)
                                        .font_weight(400)
                                        .color(ColorRgba::rgba(0xFF, 0xFF, 0xFF, 0xB8))
                                        .white_space(WhiteSpace::NoWrap)
                                        .max_lines(1)
                                        .overflow(Overflow::Hidden)
                                        .text_overflow(TextOverflow::Ellipsis);
                                    if compact() {
                                        base.display(Display::None)
                                    } else {
                                        base
                                    }
                                },
                            ),
                        )),
                )),
            Text(move || REELS[active_reel.get()].caption).style(move || {
                TypedStyle::new()
                    .font_size(if compact() { 10.5 } else { 13.0 })
                    .font_weight(400)
                    .color(ColorRgba::rgba(0xFF, 0xFF, 0xFF, 0xE6))
                    .line_height_ratio(1.3)
                    .max_lines(2)
                    .overflow(Overflow::Hidden)
                    .text_overflow(TextOverflow::Ellipsis)
            }),
        ))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_action_rail(
    active_reel: LocalSignal<usize>,
    liked: LocalSignal<[bool; REEL_COUNT]>,
    reposted: LocalSignal<[bool; REEL_COUNT]>,
    bookmarked: LocalSignal<[bool; REEL_COUNT]>,
    announcement: LocalSignal<String>,
    like_ref: NodeRef,
    compact: impl Fn() -> bool + Copy + 'static,
    haptics: ViewHaptics,
    scales: [MotionValue<f32>; 6],
    toggle_like: impl Fn(bool) + 'static,
) -> Node {
    let [like_scale, comment_scale, repost_scale, share_scale, bookmark_scale, more_scale] = scales;
    let btn_sz = move || if compact() { 32.0 } else { 44.0 };
    let icon_sz = move || if compact() { COMPACT_RAIL_ICON_PX } else { RAIL_ICON_PX };
    let more_sz = move || if compact() { 16.0 } else { 22.0 };

    let (grad_heart, outline_heart) = (gradient_heart_icon(), stroked_heart_icon());
    let like_btn = circle_button(
        "like-burst-like-btn",
        "Like reel",
        btn_sz,
        Prop::Derived(Box::new(move || {
            if liked.get()[active_reel.get()] {
                PressHaptic::Selection
            } else {
                PressHaptic::Impact(ImpactStyle::Medium)
            }
        })),
        Some(Box::new(move || liked.get()[active_reel.get()])),
        toggle_like,
    )
    .node_ref(like_ref)
    .child(
        Node::new()
            .style(move || {
                let sz = icon_sz();
                TypedStyle::row()
                    .width_px(sz)
                    .height_px(sz)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
                    .pointer_events(PointerEvents::None)
            })
            .motion_scale(like_scale)
            .child(pinned_icon(
                move || {
                    if liked.get()[active_reel.get()] {
                        grad_heart.clone()
                    } else {
                        outline_heart.clone()
                    }
                },
                icon_sz,
                move || (!liked.get()[active_reel.get()]).then_some(ColorRgba::WHITE),
            )),
    );

    let h_repost = haptics.clone();
    let repost_ic = repost_icon();
    let repost_btn = Node::new()
        .style(move || {
            if compact() {
                TypedStyle::new().display(Display::None)
            } else {
                TypedStyle::new()
            }
        })
        .child(
            circle_button(
                "like-burst-repost-btn",
                "Repost reel",
                btn_sz,
                Prop::Static(PressHaptic::Selection),
                Some(Box::new(move || reposted.get()[active_reel.get()])),
                move |from_key| {
                    let idx = untrack(|| active_reel.get());
                    let mut states = untrack(|| reposted.get());
                    states[idx] = !states[idx];
                    reposted.set(states);
                    pulse_icon(repost_scale, if states[idx] { 1.2 } else { 0.86 });
                    if from_key {
                        h_repost.selection();
                    }
                },
            )
            .child(
                Node::new()
                    .style(TypedStyle::new().pointer_events(PointerEvents::None))
                    .motion_scale(repost_scale)
                    .child(pinned_icon(
                        move || repost_ic.clone(),
                        icon_sz,
                        move || {
                            Some(if reposted.get()[active_reel.get()] {
                                REPOST_EMERALD
                            } else {
                                ColorRgba::WHITE
                            })
                        },
                    )),
            ),
        );

    let h_bm = haptics.clone();
    let (bm_filled, bm_outline) = (bookmark_filled_icon(), bookmark_outline_icon());
    let bookmark_btn = circle_button(
        "like-burst-bookmark-btn",
        "Bookmark reel",
        btn_sz,
        Prop::Static(PressHaptic::Selection),
        Some(Box::new(move || bookmarked.get()[active_reel.get()])),
        move |from_key| {
            let idx = untrack(|| active_reel.get());
            let mut states = untrack(|| bookmarked.get());
            states[idx] = !states[idx];
            bookmarked.set(states);
            announcement.set(if states[idx] { "Saved" } else { "Removed bookmark" }.to_owned());
            pulse_icon(bookmark_scale, if states[idx] { 1.2 } else { 0.86 });
            if from_key {
                h_bm.selection();
            }
        },
    )
    .child(
        Node::new()
            .style(TypedStyle::new().pointer_events(PointerEvents::None))
            .motion_scale(bookmark_scale)
            .child(pinned_icon(
                move || {
                    if bookmarked.get()[active_reel.get()] {
                        bm_filled.clone()
                    } else {
                        bm_outline.clone()
                    }
                },
                icon_sz,
                move || {
                    Some(if bookmarked.get()[active_reel.get()] {
                        BOOKMARK_AMBER
                    } else {
                        ColorRgba::WHITE
                    })
                },
            )),
    );

    Node::new()
        .test_id("like-burst-action-rail")
        .style(move || {
            TypedStyle::col()
                .align_items(FlexAlign::Center)
                .gap(if compact() { 4.0 } else { 10.0 })
                .flex_shrink(0.0)
                .pointer_events(PointerEvents::Auto)
        })
        .children((
            like_btn,
            static_rail_btn(
                RailBtnSpec {
                    test_id: "like-burst-comment-btn",
                    label: "Comment",
                    icon: comment_icon(),
                    tint: Some(ColorRgba::WHITE),
                    scale: comment_scale,
                    peak: 1.16,
                },
                icon_sz,
                btn_sz,
                haptics.clone(),
                None,
            ),
            repost_btn,
            static_rail_btn(
                RailBtnSpec {
                    test_id: "like-burst-share-btn",
                    label: "Share reel",
                    icon: share_icon(),
                    tint: Some(ColorRgba::WHITE),
                    scale: share_scale,
                    peak: 1.18,
                },
                icon_sz,
                btn_sz,
                haptics.clone(),
                Some(Box::new(compact)),
            ),
            bookmark_btn,
            static_rail_btn(
                RailBtnSpec {
                    test_id: "like-burst-more-btn",
                    label: "More options",
                    icon: more_icon(),
                    tint: None,
                    scale: more_scale,
                    peak: 1.14,
                },
                more_sz,
                btn_sz,
                haptics,
                Some(Box::new(compact)),
            ),
        ))
}
