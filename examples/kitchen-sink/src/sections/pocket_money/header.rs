//! Pocket Money Header & Animated Balance card:
//! - Hardware display cutout readout (`use_display_cutout()`)
//! - Total balance with `tabular-nums`, superscript `£` and pence (`.50`), and rolling-number
//!   `TransitionText`
//! - Quick-action chips (`+£1`, `+£5`, `+£10`) using `hit-outset-2`
//! - Info badge (`ⓘ`) with `hit-outset-3` opening a reachable `HoverCard` with allowance rules
//!   and an interactive `"Claim Weekly +£5"` button.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_motion::content::{ContentTransition, TransitionText};
use nativeview_style::{tw, TypedStyle};
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::{CursorKind, FlexWrap, Overflow};
use nativeview_tables::StylePatchExt;
use nativeview_ui::{
    glass_modifier, use_display_cutout, use_theme, use_toast, Button, ButtonSize, ButtonVariant,
    GlassSpec, HoverCard, Pressable,
};
use nativeview_view::{component, view, AnyView, ChildrenFn, Node, Text, View};

use super::model::{format_gbp, format_pence_sup, format_pounds_whole, PocketMoneyStore};

const HERO_INDIGO: ColorRgba = ColorRgba::rgb(67, 56, 202);
const HERO_SKY: ColorRgba = ColorRgba::rgb(2, 132, 199);
const HERO_TEAL: ColorRgba = ColorRgba::rgb(13, 148, 136);

#[component]
pub(super) fn PocketMoneyHeader(
    store: PocketMoneyStore,
    #[prop(into)] on_open_deposit: nativeview_reactive::Callback<()>,
) -> impl View {
    let toast = use_toast();

    let quick_chip = move |id: &'static str, label: &'static str, pence: u32| {
        let toast_c = toast.clone();
        AnyView::new(
            Pressable::builder()
                .test_id(id)
                .accessibility_label(format!("Quick add {label}"))
                .class(tw!("hit-outset-2"))
                .nv_style(
                    TypedStyle::new()
                        .padding_xy(14.0, 8.0)
                        .radius(999.0)
                        .bg(ColorRgba::rgba(255, 255, 255, 42))
                        .border(1.0, ColorRgba::rgba(255, 255, 255, 86))
                        .cursor(CursorKind::Pointer)
                        .on_hover_with(|p| p.bg(ColorRgba::rgba(255, 255, 255, 68))),
                )
                .on_press(move |()| {
                    let target = store.active_jar.peek();
                    store.deposit_to_jar(target, pence, Some("Quick deposit"), &toast_c);
                })
                .children(AnyView::new(
                    Text(label).style(
                        TypedStyle::new()
                            .font_size(13.0)
                            .font_weight(700)
                            .tabular_nums()
                            .color(ColorRgba::WHITE),
                    ),
                ))
                .build(),
        )
    };

    let toast_allowance = toast.clone();
    let allowance_hover_card = HoverCard::builder()
        .test_id("pm-allowance-hover-card")
        .trigger(AnyView::new(
            Node::new()
                .test_id("pm-allowance-info")
                .class(tw!(
                    "w-7 h-7 items-center justify-center rounded-full hit-outset-3"
                ))
                .style(
                    TypedStyle::new()
                        .bg(ColorRgba::rgba(255, 255, 255, 38))
                        .border(1.0, ColorRgba::rgba(255, 255, 255, 80))
                        .cursor(CursorKind::Pointer),
                )
                .child(Text("i").style(
                    TypedStyle::new()
                        .font_size(14.0)
                        .font_weight(800)
                        .color(ColorRgba::WHITE),
                )),
        ))
        .children(ChildrenFn::new(move || {
            let toast_btn = toast_allowance.clone();
            AnyView::new(
                Node::new()
                    .style(TypedStyle::new().flex_col().gap(8.0).max_width_px(240.0))
                    .child(Text("Weekly Allowance Rules").style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(13.0)
                            .font_weight(700)
                            .color(theme.text.primary)
                    }))
                    .child(
                        Text("Every Saturday you earn £5.00 automatically, plus bonus rewards when you tick off chores.")
                            .style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(12.0)
                                    .line_height_ratio(1.4)
                                    .color(theme.text.secondary)
                            }),
                    )
                    .child(
                        Button::builder()
                            .test_id("pm-claim-weekly")
                            .variant(ButtonVariant::Primary)
                            .size(ButtonSize::Sm)
                            .on_press(move |()| {
                                store.allowance_claims.with_mut(|c| *c = c.saturating_add(1));
                                let target = store.active_jar.peek();
                                store.deposit_to_jar(
                                    target,
                                    500,
                                    Some("Weekly allowance"),
                                    &toast_btn,
                                );
                            })
                            .children(AnyView::new(Text(move || {
                                let claims = store.allowance_claims.get();
                                if claims == 0 {
                                    "Claim Weekly +£5".to_owned()
                                } else {
                                    format!("Claim Weekly +£5 ({claims})")
                                }
                            })))
                            .build(),
                    ),
            )
        }))
        .build();

    let balance_roller = TransitionText::new("", ContentTransition::numeric())
        .segment("£", TypedStyle::new().superscript())
        .segment(
            move || format_pounds_whole(store.balance_pence.get()),
            TypedStyle::new(),
        )
        .segment(
            move || format_pence_sup(store.balance_pence.get()),
            TypedStyle::new().superscript(),
        )
        .value(move || f64::from(store.balance_pence.get()))
        .style(
            TypedStyle::new()
                .font_size(50.0)
                .font_weight(800)
                .letter_spacing(-1.0)
                .tabular_nums()
                .color(ColorRgba::WHITE),
        )
        .test_id("pm-balance-rolling");

    view! {
        Node(
            test_id: "pm-hero-card",
            style: TypedStyle::new()
                .width_pct(100.0)
                .position_relative()
                .overflow(Overflow::Clip)
                .radius(24.0)
                .padding(22.0)
                .flex_col()
                .gap(16.0)
                .linear_gradient(
                    135.0,
                    [
                        GradientStop::new(0.0, HERO_INDIGO),
                        GradientStop::new(0.55, HERO_SKY),
                        GradientStop::new(1.0, HERO_TEAL),
                    ],
                ),
        ) {
            // Subtle decorative ambient orbs behind the balance & glass pills
            Node(
                style: TypedStyle::new()
                    .position_absolute()
                    .inset_top_px(-44.0)
                    .inset_right_px(-26.0)
                    .width_px(176.0)
                    .height_px(176.0)
                    .radius(88.0)
                    .bg(ColorRgba::rgba(56, 189, 248, 88))
                    .pointer_events_none(),
            ) {}
            Node(
                style: TypedStyle::new()
                    .position_absolute()
                    .inset_bottom_px(-52.0)
                    .inset_left_px(-24.0)
                    .width_px(164.0)
                    .height_px(164.0)
                    .radius(82.0)
                    .bg(ColorRgba::rgba(250, 204, 21, 56))
                    .pointer_events_none(),
            ) {}

            // Top header bar: title + live hardware display cutout status + reachable HoverCard ⓘ
            Node(
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(8.0),
            ) {
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(8.0),
                ) {
                    Text(
                        "Maya's Pocket Money",
                        style: TypedStyle::new()
                            .font_size(14.0)
                            .font_weight(700)
                            .color(ColorRgba::rgba(255, 255, 255, 236)),
                    )
                    Node(
                        test_id: "pm-cutout-badge",
                        with: glass_modifier(Some(GlassSpec::clear().continuous_corners(true))),
                        style: TypedStyle::new()
                            .padding_xy(10.0, 4.0)
                            .radius(999.0)
                            .bg(ColorRgba::rgba(15, 23, 42, 68)),
                    ) {
                        Text(
                            move || {
                                let cutout = use_display_cutout();
                                if cutout.safe_top > 0.5 {
                                    format!("{} · {:.0}pt", cutout.kind.label(), cutout.safe_top)
                                } else {
                                    format!("Cutout: {}", cutout.kind.label())
                                }
                            },
                            style: TypedStyle::new()
                                .font_size(11.0)
                                .font_weight(600)
                                .color(ColorRgba::rgba(255, 255, 255, 232)),
                        )
                    }
                }

                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(8.0),
                ) {
                    Button(
                        test_id: "pm-reduced-motion-toggle",
                        variant: ButtonVariant::Glass,
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            store.local_reduced_motion.with_mut(|v| *v = !*v);
                        },
                    ) {
                        Text(move || {
                            if store.local_reduced_motion.get() {
                                "Motion: Reduced"
                            } else {
                                "Motion: Full"
                            }
                        })
                    }
                    {allowance_hover_card}
                }
            }

            // Rolling total balance + active jar progress subtitle
            Node(style: TypedStyle::new().flex_col().gap(4.0)) {
                Text(
                    "TOTAL BALANCE",
                    style: TypedStyle::new()
                        .font_size(11.0)
                        .font_weight(700)
                        .letter_spacing(1.1)
                        .color(ColorRgba::rgba(224, 242, 254, 215)),
                )
                Node(
                    test_id: "pm-total-balance",
                    style: TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(12.0),
                ) {
                    {balance_roller}
                }
                Text(
                    move || {
                        let idx = store.active_jar.get();
                        let jar = PocketMoneyStore::jar_meta(idx);
                        let saved = format_gbp(store.saved_for(idx));
                        let goal = format_gbp(jar.goal_pence);
                        let pct = store.progress_pct(idx);
                        format!(
                            "Saving for {} · {saved} / {goal} ({pct:.0}%) · {}",
                            jar.name,
                            store.last_activity.get(),
                        )
                    },
                    test_id: "pm-balance-subtitle",
                    style: TypedStyle::new()
                        .font_size(12.0)
                        .font_weight(500)
                        .color(ColorRgba::rgba(240, 249, 255, 224)),
                )
            }

            // Quick-action hit-outset chips + Add Pocket Money primary trigger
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
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .gap(10.0),
                ) {
                    {quick_chip("pm-quick-add-1", "+£1", 100)}
                    {quick_chip("pm-quick-add-5", "+£5", 500)}
                    {quick_chip("pm-quick-add-10", "+£10", 1000)}
                }

                Button(
                    id: "pm-hero-add-money",
                    test_id: "pm-hero-add-money",
                    variant: ButtonVariant::Glass,
                    size: ButtonSize::Sm,
                    on_press: move |()| on_open_deposit.call(()),
                ) {
                    Text("Add Pocket Money")
                }
            }
        }
    }
}
