//! Interactive `view!` showcase mounting a `nv codegen import-rn` React Native Fabric component
//! (`rating_card::RatingCard`) alongside an unregistered fallback placeholder.

use nativeview_abi::{BinWriter, FlexAlign, FlexJustify};
use nativeview_native_component::{placeholder_label, NativeComponentView};
use nativeview_reactive::SharedSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    use_theme, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Skin,
    TenantBrand, ThemeConfig, ThemeProvider,
};
use nativeview_view::{component, view, AnyView, View};

use crate::actions::{
    apply_rate_event, apply_reset_event, cycle_title, decrement_rating, increment_rating,
    select_accent, toggle_interactive, toggle_variant,
};
use crate::rating_card::{self, RatingCardRateEvent};
use crate::state::{
    format_events_summary, format_props_summary, ShowcaseState, ACCENT_PRESETS,
};
use crate::UNREGISTERED_COMPONENT_NAME;

#[component]
fn UnregisteredPlaceholder() -> impl View {
    NativeComponentView::new(UNREGISTERED_COMPONENT_NAME, || {
        let mut w = BinWriter::new();
        w.map(|m| {
            m.key("reason").str("fallback-demo");
        });
        w.finish()
    })
    .test_id("unregistered-component-node")
    .style(TypedStyle::col().width_pct(100.0).height_px(64.0).radius(8.0))
}

/// Root interactive `view!` component mounting the imported `RatingCard` component and an
/// unregistered fallback placeholder.
#[component]
pub fn NativeComponentShowcaseApp() -> impl View {
    let shared_state = SharedSignal::new(ShowcaseState::default());
    let snap = shared_state.subscribe();

    let accent_buttons: Vec<AnyView> = ACCENT_PRESETS
        .iter()
        .enumerate()
        .map(|(idx, preset)| {
            let snap_var = snap.clone();
            let snap_set = snap.clone();
            AnyView::new(view! {
                Button(
                    test_id: preset.test_id,
                    size: ButtonSize::Sm,
                    variant: move || {
                        if snap_var.with(|st| st.accent_index) == idx {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        }
                    },
                    on_press: move |()| select_accent(&snap_set, idx),
                ) {
                    Text(preset.label)
                }
            })
        })
        .collect();

    let snap_dec = snap.clone();
    let snap_inc = snap.clone();
    let snap_int = snap.clone();
    let snap_int_lbl = snap.clone();
    let snap_var_btn = snap.clone();
    let snap_var_lbl = snap.clone();
    let snap_title_btn = snap.clone();

    let snap_badge_rating = snap.clone();
    let snap_badge_op = snap.clone();

    let snap_rc_title = snap.clone();
    let snap_rc_rating = snap.clone();
    let snap_rc_max = snap.clone();
    let snap_rc_int = snap.clone();
    let snap_rc_var = snap.clone();
    let snap_rc_accent = snap.clone();
    let snap_rc_opacity = snap.clone();
    let snap_rc_rate = snap.clone();
    let snap_rc_reset = snap.clone();

    let snap_props_txt = snap.clone();
    let snap_events_txt = snap.clone();
    let snap_op_txt = snap.clone();

    let theme = ThemeConfig::new(Skin::Precision)
        .with_tenant(TenantBrand::DOCS)
        .resolve(Appearance::DARK);

    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "native-component-showcase-root",
                style: move || {
                    let t = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .max_width_px(760.0)
                        .padding(16.0)
                        .gap(12.0)
                        .bg(t.surface.base)
                        .radius(14.0)
                        .border(1.0, t.border.default)
                },
            ) {
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .align(FlexAlign::Center)
                        .justify(FlexJustify::SpaceBetween)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Text(
                        "Native Component — RN Fabric Import Showcase",
                        test_id: "showcase-title",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(18.0).color(t.text.primary)
                        },
                    )
                    Node(
                        style: TypedStyle::row()
                            .align(FlexAlign::Center)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(6.0),
                    ) {
                        Badge(
                            test_id: "badge-rating",
                            variant: BadgeVariant::Accent,
                            label: move || snap_badge_rating.with(|st| {
                                format!("Rating: {}/{}", st.rating, st.max_rating)
                            }),
                        )
                        Badge(
                            test_id: "badge-last-op",
                            variant: BadgeVariant::Neutral,
                            label: move || snap_badge_op.with(|st| st.last_op.clone()),
                        )
                    }
                }

                Text(
                    "Generated from specs/RatingCardNativeComponent.ts via nv codegen import-rn. Controls mutate typed props encoded as NvBinValue maps; host factories emit typed onRate/onReset events back to Rust.",
                    style: move || {
                        let t = use_theme();
                        TypedStyle::new().font_size(12.0).color(t.text.secondary)
                    },
                )

                Node(
                    style: move || {
                        let t = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(12.0)
                            .gap(8.0)
                            .radius(12.0)
                            .border(1.0, t.border.default)
                            .bg(t.surface.raised)
                    },
                ) {
                    Text(
                        "1. Reactive Props Controls (RatingCard)",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(13.0).color(t.text.primary)
                        },
                    )
                    Node(style: TypedStyle::row().width_pct(100.0).flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                        Button(
                            test_id: "btn-rating-dec",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| decrement_rating(&snap_dec),
                        ) {
                            Text("-1 Star")
                        }
                        Button(
                            test_id: "btn-rating-inc",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Primary,
                            on_press: move |()| increment_rating(&snap_inc),
                        ) {
                            Text("+1 Star")
                        }
                        Button(
                            test_id: "btn-toggle-interactive",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| toggle_interactive(&snap_int),
                        ) {
                            Text(move || {
                                let enabled = snap_int_lbl.with(|st| st.interactive);
                                format!("Interactive: {}", if enabled { "ON" } else { "OFF" })
                            })
                        }
                        Button(
                            test_id: "btn-toggle-variant",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| toggle_variant(&snap_var_btn),
                        ) {
                            Text(move || {
                                let v = snap_var_lbl.with(|st| st.variant.as_str());
                                format!("Variant: {v}")
                            })
                        }
                        Button(
                            test_id: "btn-cycle-title",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| cycle_title(&snap_title_btn),
                        ) {
                            Text("Cycle Title")
                        }
                        {accent_buttons}
                    }
                }

                Node(
                    style: move || {
                        let t = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(12.0)
                            .gap(8.0)
                            .radius(12.0)
                            .border(1.0, t.border.default)
                            .bg(t.surface.raised)
                    },
                ) {
                    Text(
                        "2. Registered Host Component (rating_card::RatingCard)",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(13.0).color(t.text.primary)
                        },
                    )
                    rating_card::RatingCard(
                        title: move || snap_rc_title.with(|st| st.title().to_owned()),
                        rating: move || snap_rc_rating.with(|st| st.rating),
                        max_rating: move || snap_rc_max.with(|st| st.max_rating),
                        interactive: move || snap_rc_int.with(|st| st.interactive),
                        variant: move || snap_rc_var.with(|st| st.variant),
                        accent_color: move || Some(snap_rc_accent.with(|st| st.accent().color)),
                        highlight_opacity: move || snap_rc_opacity.with(|st| st.highlight_opacity),
                        on_rate: move |ev: RatingCardRateEvent| apply_rate_event(&snap_rc_rate, ev),
                        on_reset: move |()| apply_reset_event(&snap_rc_reset),
                        test_id: "rating-card-node",
                        style: TypedStyle::col()
                            .width_pct(100.0)
                            .height_px(136.0)
                            .justify(FlexJustify::FlexEnd)
                            .radius(10.0),
                    ) {
                        Text(
                            "Slotted NV child",
                            test_id: "rating-card-slotted-child",
                            style: move || {
                                let t = use_theme();
                                TypedStyle::new()
                                    .font_size(11.0)
                                    .color(t.text.secondary)
                                    .margin_left(24.0)
                                    .margin_bottom(10.0)
                            },
                        )
                    }
                }

                Node(
                    style: move || {
                        let t = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(12.0)
                            .gap(8.0)
                            .radius(12.0)
                            .border(1.0, t.border.default)
                            .bg(t.surface.raised)
                    },
                ) {
                    Text(
                        format!(
                            "3. Unregistered Fallback Placeholder ({})",
                            placeholder_label(UNREGISTERED_COMPONENT_NAME)
                        ),
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(13.0).color(t.text.primary)
                        },
                    )
                    UnregisteredPlaceholder()
                }

                Node(
                    test_id: "inspector-card",
                    style: move || {
                        let t = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(14.0)
                            .gap(6.0)
                            .radius(12.0)
                            .border(1.0, t.border.default)
                            .bg(t.surface.sunken)
                    },
                ) {
                    Text(
                        move || snap_props_txt.with(format_props_summary),
                        test_id: "props-readout",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.primary)
                        },
                    )
                    Text(
                        move || snap_events_txt.with(format_events_summary),
                        test_id: "events-readout",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.secondary)
                        },
                    )
                    Text(
                        move || snap_op_txt.with(|st| format!("Last Op: {}", st.last_op)),
                        test_id: "op-readout",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(11.0).color(t.text.secondary)
                        },
                    )
                }
            }
        }
    }
}
