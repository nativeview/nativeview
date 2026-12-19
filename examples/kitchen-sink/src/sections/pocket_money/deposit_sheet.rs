//! Liquid Glass Bottom Sheet + tactile `RotaryDial` amount picker with live rolling-number
//! preview, detents, rubber-banding, and target-jar selector.

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_interop::traits::{use_trait, ReducedMotion};
use nativeview_motion::content::{ContentTransition, TransitionText};
use nativeview_reactive::Callback;
use nativeview_style::TypedStyle;
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    use_theme, use_toast, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, RotaryDial,
    RotaryDialVariant, Sheet, SheetDetent, SheetEdge, SheetVariant,
};
use nativeview_view::{component, view, View};

use super::model::{format_pence_sup, format_pounds_whole, PocketMoneyStore, JARS};

#[component]
pub(super) fn AddMoneySheet(
    store: PocketMoneyStore,
    #[prop(into)] on_closed: Callback<()>,
) -> impl View {
    let toast = use_toast();
    let dial_pence = move || (store.dial_amount_gbp.get().clamp(0.0, 50.0) * 100.0).round() as u32;

    view! {
        Sheet(
            test_id: "pm-deposit-sheet",
            open: move || store.sheet_open.get(),
            edge: SheetEdge::Bottom,
            variant: SheetVariant::Glass,
            detents: vec![SheetDetent::Fraction(0.72), SheetDetent::Full],
            initial_detent: 0usize,
            show_handle: Some(true),
            previous_focus: "pm-action-add-money",
            title: "Add Pocket Money",
            close_label: "Cancel",
            close_test_id: "pm-sheet-close",
            accessibility_label: "Add pocket money bottom sheet",
            on_open_change: move |next: bool| {
                store.sheet_open.set(next);
                if !next {
                    on_closed.call(());
                }
            },
            on_close: move |()| {
                store.sheet_open.set(false);
                on_closed.call(());
            },
        ) {
            Node(
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_col()
                    .align_items(FlexAlign::Center)
                    .gap(14.0)
                    .padding_xy(18.0, 12.0),
            ) {
                // Target jar picker
                Node(
                    style: TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center)
                        .gap(6.0),
                ) {
                    for (idx, meta) in JARS.iter().enumerate() {
                        Button(
                            test_id: format!("pm-sheet-jar-{idx}"),
                            variant: move || {
                                if store.dial_jar.get() == idx {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Outline
                                }
                            },
                            size: ButtonSize::Sm,
                            on_press: move |()| {
                                store.dial_jar.set(idx);
                                store.active_jar.set(idx);
                            },
                        ) {
                            Text(meta.name)
                        }
                    }
                }

                // Live rolling amount preview + jar badge
                Node(
                    style: TypedStyle::new()
                        .flex_col()
                        .align_items(FlexAlign::Center)
                        .gap(4.0),
                ) {
                    {TransitionText::new("", ContentTransition::numeric())
                        .segment("£", TypedStyle::new().superscript())
                        .segment(
                            move || format_pounds_whole(dial_pence()),
                            TypedStyle::new(),
                        )
                        .segment(
                            move || format_pence_sup(dial_pence()),
                            TypedStyle::new().superscript(),
                        )
                        .value(move || f64::from(dial_pence()))
                        .style(move || {
                            TypedStyle::new()
                                .font_size(38.0)
                                .font_weight(800)
                                .tabular_nums()
                                .color(use_theme().text.primary)
                        })
                        .test_id("pm-sheet-amount-preview")}
                    Badge(
                        test_id: "pm-sheet-target-badge",
                        label: move || {
                            let jar = PocketMoneyStore::jar_meta(store.dial_jar.get());
                            format!("Deposit into {}", jar.name)
                        },
                        variant: BadgeVariant::Accent,
                    )
                }

                // Tactile RotaryDial (£0-£50 with detents, rubber-banding, Glass thumb)
                RotaryDial(
                    test_id: "pm-rotary-dial",
                    value: move || Some(store.dial_amount_gbp.get()),
                    min: 0.0,
                    max: 50.0,
                    step: 1.0,
                    page_steps: 5,
                    detent_count: Some(25),
                    rubber_band: true,
                    inertia: true,
                    reduced_motion: move || Some(use_trait::<ReducedMotion>()),
                    size_px: 176.0,
                    track_width_px: 11.0,
                    show_ticks: Some(true),
                    show_needle: true,
                    variant: RotaryDialVariant::Glass,
                    accessibility_label: "Pocket money deposit dial",
                    subtitle: "£0 – £50",
                    value_text: move || Some(Cow::Owned(format!("£{:.0}", store.dial_amount_gbp.get()))),
                    on_change: move |v: f64| store.dial_amount_gbp.set(v.round().clamp(0.0, 50.0)),
                )

                // Quick amount chips
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center)
                        .gap(8.0),
                ) {
                    for amt in [2.0_f64, 5.0, 10.0, 25.0] {
                        Button(
                            test_id: format!("pm-sheet-preset-{}", amt as u32),
                            variant: move || {
                                if (store.dial_amount_gbp.get() - amt).abs() < 0.5 {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Outline
                                }
                            },
                            size: ButtonSize::Sm,
                            on_press: move |()| store.dial_amount_gbp.set(amt),
                        ) {
                            Text(format!("£{}", amt as u32))
                        }
                    }
                }

                // Confirm button
                Node(
                    style: TypedStyle::new()
                        .width_pct(100.0)
                        .max_width_px(320.0)
                        .flex_row()
                        .justify_content(FlexJustify::Center),
                ) {
                    Button(
                        test_id: "pm-sheet-confirm",
                        variant: ButtonVariant::Primary,
                        size: ButtonSize::Md,
                        disabled: move || dial_pence() == 0,
                        on_press: {
                            let toast_confirm = toast.clone();
                            move |()| {
                                let pence = dial_pence();
                                let jar_idx = store.dial_jar.peek();
                                store.sheet_open.set(false);
                                on_closed.call(());
                                store.deposit_to_jar(
                                    jar_idx,
                                    pence,
                                    Some("Dialed deposit"),
                                    &toast_confirm,
                                );
                            }
                        },
                    ) {
                        Text(move || {
                            let jar = PocketMoneyStore::jar_meta(store.dial_jar.get());
                            format!(
                                "Add £{:.0} to {}",
                                store.dial_amount_gbp.get(),
                                jar.name,
                            )
                        })
                    }
                }
            }
        }
    }
}
