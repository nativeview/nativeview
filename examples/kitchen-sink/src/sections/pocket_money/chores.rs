//! Chores & Rewards checklist with live `LottieView` trim-checkmark celebration feedback.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_interop::traits::{use_trait, ReducedMotion};
use nativeview_lottie::{LottieFit, LottieLoopMode, LottieView};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{CursorKind, FlexWrap};
use nativeview_tables::StylePatchExt;
use nativeview_ui::{
    use_theme, use_toast, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Pressable,
};
use nativeview_view::{component, view, AnyView, Show, View};

use crate::sections::effects::trim_checkmark_morph_asset;

use super::model::{format_gbp, PocketMoneyStore, CHORES};

#[component]
pub(super) fn ChoresChecklist(store: PocketMoneyStore) -> impl View {
    let toast = use_toast();

    let rows: Vec<AnyView> = CHORES
        .iter()
        .map(|chore| {
            let chore = *chore;
            let toast_row = toast.clone();
            AnyView::new(
                Pressable::builder()
                    .test_id(format!("pm-chore-{}", chore.id))
                    .accessibility_label(format!(
                        "{}, reward {}",
                        chore.title,
                        format_gbp(chore.reward_pence)
                    ))
                    .nv_style(move || {
                        let theme = use_theme();
                        let done = store.chores_done.with(|a| a[chore.id]);
                        let hover = theme.state.hover;
                        TypedStyle::new()
                            .width_pct(100.0)
                            .min_height_px(56.0)
                            .padding_xy(14.0, 10.0)
                            .radius(14.0)
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::SpaceBetween)
                            .gap(12.0)
                            .bg(if done {
                                theme.status.success.subtle
                            } else {
                                theme.surface.base
                            })
                            .border(
                                1.0,
                                if done {
                                    theme.status.success.solid
                                } else {
                                    theme.border.subtle
                                },
                            )
                            .cursor(CursorKind::Pointer)
                            .on_hover_with(|p| p.bg(hover))
                    })
                    .on_press(move |()| store.toggle_chore(chore.id, &toast_row))
                    .children(AnyView::new(view! {
                        Node(
                            style: TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(12.0)
                                .flex_shrink(1.0)
                                .min_width_px(0.0),
                        ) {
                            Node(
                                style: move || {
                                    let theme = use_theme();
                                    let done = store.chores_done.with(|a| a[chore.id]);
                                    TypedStyle::new()
                                        .width_px(24.0)
                                        .height_px(24.0)
                                        .radius(12.0)
                                        .flex_shrink(0.0)
                                        .align_items(FlexAlign::Center)
                                        .justify_content(FlexJustify::Center)
                                        .bg(if done {
                                            theme.status.success.solid
                                        } else {
                                            ColorRgba::TRANSPARENT
                                        })
                                        .border(
                                            2.0,
                                            if done {
                                                theme.status.success.solid
                                            } else {
                                                theme.border.strong
                                            },
                                        )
                                },
                            ) {
                                Text(
                                    move || if store.chores_done.with(|a| a[chore.id]) { "✓" } else { "" },
                                    style: TypedStyle::new()
                                        .font_size(13.0)
                                        .font_weight(800)
                                        .color(ColorRgba::WHITE),
                                )
                            }

                            Node(style: TypedStyle::new().flex_col().gap(2.0).min_width_px(0.0)) {
                                Text(
                                    chore.title,
                                    style: move || {
                                        let theme = use_theme();
                                        TypedStyle::new()
                                            .font_size(14.0)
                                            .font_weight(600)
                                            .color(theme.text.primary)
                                    },
                                )
                                Text(
                                    chore.detail,
                                    style: move || {
                                        let theme = use_theme();
                                        TypedStyle::new()
                                            .font_size(12.0)
                                            .color(theme.text.secondary)
                                    },
                                )
                            }
                        }

                        Badge(
                            test_id: format!("pm-chore-status-{}", chore.id),
                            label: move || {
                                if store.chores_done.with(|a| a[chore.id]) {
                                    format!("Earned +{}", format_gbp(chore.reward_pence))
                                } else {
                                    format!("+{}", format_gbp(chore.reward_pence))
                                }
                            },
                            variant: move || {
                                if store.chores_done.with(|a| a[chore.id]) {
                                    BadgeVariant::Success
                                } else {
                                    BadgeVariant::Accent
                                }
                            },
                        )
                    }))
                    .build(),
            )
        })
        .collect();

    view! {
        Node(
            test_id: "pm-chores-card",
            style: move || {
                let theme = use_theme();
                let highlighted = store.chores_highlighted.get();
                TypedStyle::new()
                    .width_pct(100.0)
                    .flex_col()
                    .gap(12.0)
                    .padding(18.0)
                    .radius(20.0)
                    .bg(theme.surface.subtle)
                    .border(
                        if highlighted { 2.0 } else { 1.0 },
                        if highlighted {
                            theme.status.accent.solid
                        } else {
                            theme.border.subtle
                        },
                    )
            },
        ) {
            Node(
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(10.0),
            ) {
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(10.0),
                ) {
                    Node(
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .width_px(48.0)
                                .height_px(48.0)
                                .radius(14.0)
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::Center)
                                .bg(theme.surface.base)
                                .border(1.0, theme.border.subtle)
                                .flex_shrink(0.0)
                        },
                    ) {
                        LottieView(
                            test_id: Some("pm-chore-lottie-check"),
                            asset: trim_checkmark_morph_asset(),
                            playing: move || store.check_play_seq.get() > 0,
                            loop_mode: LottieLoopMode::Once,
                            speed: 1.25,
                            progress: move || {
                                if store.check_play_seq.get() == 0 {
                                    Some(1.0)
                                } else {
                                    None
                                }
                            },
                            reduced_motion: move || use_trait::<ReducedMotion>(),
                            reduced_motion_frame: 58.0,
                            fit: LottieFit::Contain,
                            play_seq: move || store.check_play_seq.get(),
                            style: Some(TypedStyle::new().width_px(40.0).height_px(40.0)),
                        )
                    }

                    Node(style: TypedStyle::new().flex_col().gap(2.0)) {
                        Text(
                            "Chores Checklist",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(16.0)
                                    .font_weight(700)
                                    .color(theme.text.primary)
                            },
                        )
                        Text(
                            "Tap a chore to earn pocket money, play the Lottie checkmark, and fire confetti.",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(12.0)
                                    .color(theme.text.secondary)
                            },
                        )
                    }
                }

                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(8.0),
                ) {
                    {Show::new(
                        move || store.chores_done.with(|a| a.iter().any(|&v| v)),
                        move || view! {
                            Button(
                                test_id: "pm-chores-reset",
                                variant: ButtonVariant::Ghost,
                                size: ButtonSize::Sm,
                                on_press: move |()| store.reset_chores(),
                            ) {
                                Text("Reset")
                            }
                        },
                    )}
                    Badge(
                        test_id: "pm-chores-progress",
                        label: move || {
                            let done = store
                                .chores_done
                                .with(|a| a.iter().filter(|&&v| v).count());
                            format!("{done} / {} done", CHORES.len())
                        },
                        variant: BadgeVariant::Neutral,
                    )
                }
            }

            Node(style: TypedStyle::new().width_pct(100.0).flex_col().gap(8.0)) {
                {rows}
            }
        }
    }
}
