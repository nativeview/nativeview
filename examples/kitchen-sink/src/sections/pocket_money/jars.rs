//! Savings Jars Carousel, 3D Flip Cards, Lottie Badges, and Hero Shared-Element Zoom Detail View.
//!
//! Composes:
//! - Native horizontal scroll snapping (`snap-x snap-mandatory snap-center`, `on_scroll_snap`)
//! - 3D card flip (`perspective(900)`, `preserve-3d`, `rotate_y(0° <-> 180°)`, `backface-hidden`)
//!   with a working `"Quick +£5"` button on the back face and reduced-motion cross-fade fallback
//! - Per-jar `LottieView` vector animation badges
//! - `Hero` shared-element zoom transition into `JarDetailView` with Back dismissal.

use nativeview_abi::{ColorRgba, Dimension, FlexAlign, FlexJustify};
use nativeview_interop::traits::{use_trait, ReducedMotion};
use nativeview_lottie::{LottieFit, LottieLoopMode, LottieView};
use nativeview_reactive::Callback;
use nativeview_router::{define_routes, use_router, Hero, HeroTransitionMode};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    CursorKind, FlexWrap, Overflow, Position, ScrollSnapStop, ScrollSnapStrictness, WhiteSpace,
};
use nativeview_ui::{
    use_theme, use_toast, AttributedText, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
    TextSpan,
};
use nativeview_view::{component, view, AnyView, Node, View};

use super::model::{
    format_gbp, format_pence_sup, format_pounds_whole, PocketMoneyStore, JARS,
};

define_routes! {
    pub(super) enum PocketMoneyRoute {
        #[route("/")]
        Home,
        #[route("/jar/:id")]
        JarDetail { id: u8 },
    }
}

const JAR_CARD_W: f32 = 252.0;
const JAR_CARD_H: f32 = 228.0;

#[component]
pub(super) fn SavingsJarsCarousel(store: PocketMoneyStore) -> impl View {
    let nav = use_router::<PocketMoneyRoute>();
    let toast = use_toast();

    let cards: Vec<AnyView> = JARS
        .iter()
        .enumerate()
        .map(|(idx, meta)| {
            let meta = *meta;
            let nav_card = nav;
            let toast_back = toast.clone();

            let hero_header = view! {
                Node(
                    test_id: format!("pm-jar-hero-banner-{idx}"),
                    style: TypedStyle::new()
                        .width_pct(100.0)
                        .height_px(76.0)
                        .radius(14.0)
                        .padding_xy(12.0, 10.0)
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(10.0)
                        .bg(meta.accent),
                ) {
                    Node(style: TypedStyle::new().flex_col().gap(2.0).flex_shrink(1.0).min_width_px(0.0)) {
                        Text(
                            meta.name,
                            style: TypedStyle::new()
                                .font_size(15.0)
                                .font_weight(700)
                                .color(ColorRgba::WHITE),
                        )
                        Text(
                            meta.subtitle,
                            style: TypedStyle::new()
                                .font_size(11.0)
                                .color(ColorRgba::rgba(255, 255, 255, 215)),
                        )
                    }
                    LottieView(
                        test_id: Some(meta.lottie_test_id),
                        asset: meta.emblem.asset(),
                        playing: true,
                        loop_mode: LottieLoopMode::Loop,
                        speed: 1.0,
                        reduced_motion: move || use_trait::<ReducedMotion>(),
                        reduced_motion_frame: meta.emblem.poster_frame(),
                        fit: LottieFit::Contain,
                        style: Some(TypedStyle::new().width_px(50.0).height_px(50.0).flex_shrink(0.0)),
                    )
                }
            };
            let hero = Hero::new(meta.hero_tag, hero_header)
                .transition_mode(HeroTransitionMode::Native);

            AnyView::new(view! {
                // Scroll-snapping item & 3D perspective stage
                Node(
                    test_id: format!("pm-jar-card-{idx}"),
                    style: TypedStyle::new()
                        .width_px(JAR_CARD_W)
                        .height_px(JAR_CARD_H)
                        .flex_shrink(0.0)
                        .snap_center()
                        .scroll_snap_stop(ScrollSnapStop::Always)
                        .perspective(900.0),
                ) {
                    // 3D preserve-3d flipper container
                    Node(
                        test_id: format!("pm-jar-flipper-{idx}"),
                        style: move || {
                            let reduced = use_trait::<ReducedMotion>();
                            let flipped = store.is_flipped(idx);
                            let angle = if reduced || !flipped { 0.0 } else { 180.0 };
                            let mut s = TypedStyle::new()
                                .width_px(JAR_CARD_W)
                                .height_px(JAR_CARD_H)
                                .preserve_3d()
                                .rotate_y(angle);
                            if !reduced {
                                s = s.transition_transform().duration_ms(420);
                            }
                            s
                        },
                    ) {
                        // FRONT FACE (0 deg)
                        Node(
                            test_id: format!("pm-jar-front-{idx}"),
                            style: move || {
                                let theme = use_theme();
                                let reduced = use_trait::<ReducedMotion>();
                                let flipped = store.is_flipped(idx);
                                let selected = store.active_jar.get() == idx;
                                let mut s = TypedStyle::new()
                                    .position(Position::Absolute)
                                    .inset_top(Dimension::Points(0.0))
                                    .inset_left(Dimension::Points(0.0))
                                    .width_px(JAR_CARD_W)
                                    .height_px(JAR_CARD_H)
                                    .flex_col()
                                    .justify_content(FlexJustify::SpaceBetween)
                                    .padding(12.0)
                                    .radius(18.0)
                                    .bg(theme.surface.base)
                                    .border(
                                        if selected { 2.0 } else { 1.0 },
                                        if selected { meta.accent } else { theme.border.default },
                                    )
                                    .backface_hidden();
                                if reduced {
                                    s = s.opacity(if flipped { 0.0 } else { 1.0 });
                                    if flipped {
                                        s = s.pointer_events_none();
                                    }
                                }
                                s
                            },
                        ) {
                            {hero}

                            // Saved balance + progress bar
                            Node(style: TypedStyle::new().width_pct(100.0).flex_col().gap(6.0)) {
                                Node(
                                    style: TypedStyle::new()
                                        .width_pct(100.0)
                                        .flex_row()
                                        .align_items(FlexAlign::Center)
                                        .justify_content(FlexJustify::SpaceBetween),
                                ) {
                                    AttributedText(
                                        test_id: format!("pm-jar-amount-{idx}"),
                                        font_size: 20.0,
                                    ) {
                                        TextSpan(
                                            text: "£",
                                            nv_style: move || {
                                                TypedStyle::new()
                                                    .superscript()
                                                    .font_weight(700)
                                                    .color(use_theme().text.primary)
                                            },
                                        )
                                        TextSpan(
                                            text: move || format_pounds_whole(store.saved_for(idx)),
                                            nv_style: move || {
                                                TypedStyle::new()
                                                    .font_weight(800)
                                                    .tabular_nums()
                                                    .color(use_theme().text.primary)
                                            },
                                        )
                                        TextSpan(
                                            text: move || format_pence_sup(store.saved_for(idx)),
                                            nv_style: move || {
                                                TypedStyle::new()
                                                    .superscript()
                                                    .font_weight(700)
                                                    .tabular_nums()
                                                    .color(use_theme().text.secondary)
                                            },
                                        )
                                    }
                                    Text(
                                        move || {
                                            format!(
                                                "{:.0}% of {}",
                                                store.progress_pct(idx),
                                                format_gbp(meta.goal_pence),
                                            )
                                        },
                                        style: move || {
                                            TypedStyle::new()
                                                .font_size(11.0)
                                                .font_weight(600)
                                                .tabular_nums()
                                                .white_space(WhiteSpace::NoWrap)
                                                .flex_shrink(0.0)
                                                .color(use_theme().text.secondary)
                                        },
                                    )
                                }

                                // Progress track
                                Node(
                                    style: move || {
                                        TypedStyle::new()
                                            .width_pct(100.0)
                                            .height_px(8.0)
                                            .radius(999.0)
                                            .overflow(Overflow::Hidden)
                                            .bg(use_theme().surface.subtle)
                                    },
                                ) {
                                    Node(
                                        style: move || {
                                            TypedStyle::new()
                                                .width_pct(store.progress_pct(idx))
                                                .height_pct(100.0)
                                                .radius(999.0)
                                                .bg(meta.accent)
                                        },
                                    ) {}
                                }
                            }

                            // Front actions: Flip & Hero Details
                            Node(
                                style: TypedStyle::new()
                                    .width_pct(100.0)
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .justify_content(FlexJustify::SpaceBetween)
                                    .gap(8.0),
                            ) {
                                Button(
                                    test_id: format!("pm-jar-flip-{idx}"),
                                    variant: ButtonVariant::Outline,
                                    size: ButtonSize::Sm,
                                    on_press: move |()| {
                                        store.active_jar.set(idx);
                                        store.toggle_flip(idx);
                                    },
                                ) {
                                    Text("Flip")
                                }
                                Button(
                                    test_id: format!("pm-jar-details-{idx}"),
                                    variant: ButtonVariant::Secondary,
                                    size: ButtonSize::Sm,
                                    on_press: move |()| {
                                        store.active_jar.set(idx);
                                        let _ = nav_card.push(PocketMoneyRoute::JarDetail {
                                            id: meta.id,
                                        });
                                    },
                                ) {
                                    Text("Details")
                                }
                            }
                        }

                        // BACK FACE (rotated 180 deg around Y)
                        Node(
                            test_id: format!("pm-jar-back-{idx}"),
                            style: move || {
                                let reduced = use_trait::<ReducedMotion>();
                                let flipped = store.is_flipped(idx);
                                let mut s = TypedStyle::new()
                                    .position(Position::Absolute)
                                    .inset_top(Dimension::Points(0.0))
                                    .inset_left(Dimension::Points(0.0))
                                    .width_px(JAR_CARD_W)
                                    .height_px(JAR_CARD_H)
                                    .flex_col()
                                    .justify_content(FlexJustify::SpaceBetween)
                                    .padding(14.0)
                                    .radius(18.0)
                                    .bg(meta.accent_deep)
                                    .border(2.0, meta.accent)
                                    .backface_hidden();
                                if reduced {
                                    s = s.opacity(if flipped { 1.0 } else { 0.0 });
                                    if !flipped {
                                        s = s.pointer_events_none();
                                    }
                                } else {
                                    s = s.rotate_y(180.0);
                                }
                                s
                            },
                        ) {
                            Node(
                                style: TypedStyle::new()
                                    .width_pct(100.0)
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .justify_content(FlexJustify::SpaceBetween),
                            ) {
                                Text(
                                    format!("{} Plan", meta.name),
                                    style: TypedStyle::new()
                                        .font_size(15.0)
                                        .font_weight(700)
                                        .color(ColorRgba::WHITE),
                                )
                                Badge(label: "180°", variant: BadgeVariant::Success)
                            }

                            Node(style: TypedStyle::new().flex_col().gap(6.0)) {
                                Text(
                                    format!(
                                        "Weekly target: {}/week",
                                        format_gbp(meta.weekly_target_pence),
                                    ),
                                    style: TypedStyle::new()
                                        .font_size(13.0)
                                        .font_weight(600)
                                        .tabular_nums()
                                        .color(ColorRgba::rgba(255, 255, 255, 238)),
                                )
                                Text(
                                    move || {
                                        let saved = store.saved_for(idx);
                                        let remaining = meta.goal_pence.saturating_sub(saved);
                                        if remaining == 0 {
                                            "Goal reached! Ready to celebrate.".to_owned()
                                        } else {
                                            format!(
                                                "{} left to reach {}",
                                                format_gbp(remaining),
                                                format_gbp(meta.goal_pence),
                                            )
                                        }
                                    },
                                    test_id: format!("pm-jar-back-remaining-{idx}"),
                                    style: TypedStyle::new()
                                        .font_size(12.0)
                                        .tabular_nums()
                                        .color(ColorRgba::rgba(226, 232, 240, 224)),
                                )
                            }

                            Node(
                                style: TypedStyle::new()
                                    .width_pct(100.0)
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .justify_content(FlexJustify::SpaceBetween)
                                    .gap(8.0),
                            ) {
                                Button(
                                    test_id: format!("pm-jar-back-add-{idx}"),
                                    variant: ButtonVariant::Primary,
                                    size: ButtonSize::Sm,
                                    on_press: move |()| {
                                        store.deposit_to_jar(
                                            idx,
                                            500,
                                            Some("Back-face boost"),
                                            &toast_back,
                                        );
                                    },
                                ) {
                                    Text("Quick +£5")
                                }
                                Button(
                                    test_id: format!("pm-jar-back-flip-{idx}"),
                                    variant: ButtonVariant::Glass,
                                    size: ButtonSize::Sm,
                                    on_press: move |()| store.toggle_flip(idx),
                                ) {
                                    Text("Front")
                                }
                            }
                        }
                    }
                }
            })
        })
        .collect();

    let dots: Vec<AnyView> = JARS
        .iter()
        .enumerate()
        .map(|(idx, meta)| {
            let accent = meta.accent;
            AnyView::new(
                Node::new()
                    .test_id(format!("pm-jar-dot-{idx}"))
                    .style(move || {
                        let theme = use_theme();
                        let active = store.active_jar.get() == idx;
                        TypedStyle::new()
                            .width_px(if active { 22.0 } else { 8.0 })
                            .height_px(8.0)
                            .radius(999.0)
                            .bg(if active { accent } else { theme.border.strong })
                            .cursor(CursorKind::Pointer)
                    })
                    .on_press(move |_| store.active_jar.set(idx)),
            )
        })
        .collect();

    let carousel = Node::new()
        .test_id("pm-jars-carousel")
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_pct(100.0)
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(16.0)
                .padding_xy(20.0, 14.0)
                .radius(20.0)
                .bg(theme.surface.subtle)
                .border(1.0, theme.border.subtle)
                .overflow_x(Overflow::Auto)
                .overflow_y(Overflow::Hidden)
                .scroll_snap_x()
                .scroll_snap_strictness(ScrollSnapStrictness::Mandatory)
        })
        .on_scroll_snap(move |cx| {
            if let Some(idx) = cx.event().scroll_snap_index() {
                store.active_jar.set((idx as usize).min(JARS.len() - 1));
            }
        })
        .children(cards);

    view! {
        Node(
            test_id: "pm-jars-section",
            style: TypedStyle::new().width_pct(100.0).flex_col().gap(10.0),
        ) {
            Node(
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(8.0),
            ) {
                Node(style: TypedStyle::new().flex_col().gap(2.0)) {
                    Text(
                        "Savings Jars",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(17.0)
                                .font_weight(700)
                                .color(theme.text.primary)
                        },
                    )
                    Text(
                        "Swipe to snap between jars, flip in 3D for weekly targets, or tap Details to zoom.",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(12.0)
                                .color(theme.text.secondary)
                        },
                    )
                }

                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(10.0),
                ) {
                    Badge(
                        test_id: "pm-active-jar-pill",
                        label: move || {
                            let idx = store.active_jar.get();
                            format!(
                                "{} ({}/{})",
                                PocketMoneyStore::jar_meta(idx).name,
                                idx + 1,
                                JARS.len(),
                            )
                        },
                        variant: BadgeVariant::Accent,
                    )
                    Node(
                        style: TypedStyle::new()
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .gap(6.0),
                    ) {
                        {dots}
                    }
                }
            }

            {carousel}
        }
    }
}

/// Destination route opened via `Hero` shared-element zoom from any jar card's `"Details"` button.
#[component]
pub(super) fn JarDetailView(
    id: u8,
    store: PocketMoneyStore,
    #[prop(into)] on_open_deposit: Callback<usize>,
) -> impl View {
    let nav = use_router::<PocketMoneyRoute>();
    let toast = use_toast();
    let idx = usize::from(id).min(JARS.len() - 1);
    let meta = *PocketMoneyStore::jar_meta(idx);

    let detail_banner = view! {
        Node(
            test_id: "pm-jar-detail-hero",
            style: TypedStyle::new()
                .width_pct(100.0)
                .min_height_px(136.0)
                .radius(20.0)
                .padding(20.0)
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(16.0)
                .bg(meta.accent),
        ) {
            Node(style: TypedStyle::new().flex_col().gap(6.0).flex_shrink(1.0).min_width_px(0.0)) {
                Text(
                    meta.name,
                    style: TypedStyle::new()
                        .font_size(24.0)
                        .font_weight(800)
                        .color(ColorRgba::WHITE),
                )
                Text(
                    meta.subtitle,
                    style: TypedStyle::new()
                        .font_size(13.0)
                        .color(ColorRgba::rgba(255, 255, 255, 224)),
                )
                Text(
                    move || {
                        format!(
                            "{} saved of {} goal ({:.0}%)",
                            format_gbp(store.saved_for(idx)),
                            format_gbp(meta.goal_pence),
                            store.progress_pct(idx),
                        )
                    },
                    test_id: "pm-jar-detail-progress",
                    style: TypedStyle::new()
                        .font_size(14.0)
                        .font_weight(700)
                        .tabular_nums()
                        .color(ColorRgba::WHITE),
                )
            }
            LottieView(
                test_id: Some("pm-jar-detail-lottie"),
                asset: meta.emblem.asset(),
                playing: true,
                loop_mode: LottieLoopMode::Loop,
                speed: 1.0,
                reduced_motion: move || use_trait::<ReducedMotion>(),
                reduced_motion_frame: meta.emblem.poster_frame(),
                fit: LottieFit::Contain,
                style: Some(TypedStyle::new().width_px(82.0).height_px(82.0).flex_shrink(0.0)),
            )
        }
    };

    let hero = Hero::new(meta.hero_tag, detail_banner).transition_mode(HeroTransitionMode::Native);
    let toast_boost = toast.clone();

    view! {
        Node(
            test_id: "pm-jar-detail-view",
            style: move || {
                let theme = use_theme();
                TypedStyle::new()
                    .width_pct(100.0)
                    .flex_col()
                    .gap(16.0)
                    .padding(18.0)
                    .radius(22.0)
                    .bg(theme.surface.subtle)
                    .border(1.0, theme.border.subtle)
            },
        ) {
            Node(
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(10.0),
            ) {
                Button(
                    test_id: "pm-jar-detail-back",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        let _ = nav.pop();
                    },
                ) {
                    Text("← Back to Jars")
                }
                Badge(label: "Hero Zoom Detail", variant: BadgeVariant::Accent)
            }

            {hero}

            Node(
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(10.0),
            ) {
                Text(
                    move || {
                        let rem = meta.goal_pence.saturating_sub(store.saved_for(idx));
                        if rem == 0 {
                            "Goal reached! You have enough to get this!".to_owned()
                        } else {
                            let weeks = rem.div_ceil(meta.weekly_target_pence.max(1));
                            format!(
                                "{} to go · about {weeks} week(s) at {}/week",
                                format_gbp(rem),
                                format_gbp(meta.weekly_target_pence),
                            )
                        }
                    },
                    style: move || {
                        TypedStyle::new()
                            .font_size(13.0)
                            .line_height_ratio(1.4)
                            .tabular_nums()
                            .color(use_theme().text.secondary)
                    },
                )

                Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                    Button(
                        test_id: "pm-jar-detail-add-5",
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            store.deposit_to_jar(idx, 500, Some("Jar detail boost"), &toast_boost);
                        },
                    ) {
                        Text("+£5 to Jar")
                    }
                    Button(
                        test_id: "pm-jar-detail-open-dial",
                        variant: ButtonVariant::Primary,
                        size: ButtonSize::Sm,
                        on_press: move |()| on_open_deposit.call(idx),
                    ) {
                        Text("Dial Custom Amount")
                    }
                }
            }
        }
    }
}
