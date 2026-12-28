//! Interactive `"rounded-drawer"` demo: a mobile workspace-sharing frame built with
//! `RoundedScreen`, `SheetPresenter`, concentric nested cards, and `Drawer`.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    Button, ButtonSize, ButtonVariant, Col, DisplayCornerRadii, Drawer, Input,
    PresenterEffectConfig, RoundedScreen, Row, Separator, SheetDetent, SheetEdge, SheetPresenter,
    Switch, use_theme,
};
use nativeview_view::{AnyView, ChildrenFn, Node, Text, View, component, view};

use super::source::region;

const ROUNDED_DRAWER_SNIPPETS_RS: &str = include_str!("../../snippets/rounded_drawer.rs");

/// Single-sources the `"rounded-drawer"` `Code` tab directly from the compiled `rounded_drawer`
/// region in `snippets/rounded_drawer.rs`.
pub fn rounded_drawer_source() -> String {
    let body = region(ROUNDED_DRAWER_SNIPPETS_RS, "rounded_drawer");
    format!(
        "use nativeview_reactive::Signal;\nuse nativeview_ui::prelude::*;\nuse nativeview_view::{{AnyView, ChildrenFn, Text, View, component, view}};\n\n{body}"
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DeviceFrame {
    Phone,
    Fold,
    Square,
}

impl DeviceFrame {
    const fn corners(self) -> DisplayCornerRadii {
        match self {
            Self::Phone => DisplayCornerRadii::iphone_16_pro(),
            Self::Fold => DisplayCornerRadii::iphone_duo_cover(false, false),
            Self::Square => DisplayCornerRadii::ZERO,
        }
    }
}

#[component]
fn MemberRow(name: &'static str, role: &'static str) -> impl View {
    Node::new()
        .style(
            TypedStyle::row()
                .width_pct(100.0)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(12.0)
                .padding_y(6.0),
        )
        .child(Text(name).style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .font_size(theme.typography.ui.size)
                .font_weight(500)
                .color(theme.text.primary)
        }))
        .child(Text(role).style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .font_size(theme.typography.caption.size)
                .color(theme.text.secondary)
        }))
}

#[component]
pub fn RoundedDrawerDemo() -> impl View {
    let open = Signal::new(false);
    let frame = LocalSignal::new(DeviceFrame::Phone);
    let edge = LocalSignal::new(SheetEdge::Bottom);
    let share_link = Signal::new(String::from("https://acme.app/w/design-systems"));
    let public_link = Signal::new(true);
    let allow_edit = Signal::new(false);

    view! {
        Node(
            test_id: "pg-rounded-drawer-root",
            style: TypedStyle::col()
                .width_pct(100.0)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .padding_y(16.0)
                .gap(14.0),
        ) {
            Row(
                gap: 12.0,
                nv_style: TypedStyle::row()
                    .width_pct(100.0)
                    .max_width_px(380.0)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .flex_wrap(FlexWrap::Wrap)
                    .gap(8.0),
            ) {
                Row(gap: 4.0) {
                    Button(
                        test_id: "pg-rounded-drawer-profile-phone",
                        label: "Phone",
                        size: ButtonSize::Sm,
                        variant: move || if frame.get() == DeviceFrame::Phone { ButtonVariant::Primary } else { ButtonVariant::Outline },
                        on_press: move |()| frame.set(DeviceFrame::Phone),
                    )
                    Button(
                        test_id: "pg-rounded-drawer-profile-fold",
                        label: "Fold",
                        size: ButtonSize::Sm,
                        variant: move || if frame.get() == DeviceFrame::Fold { ButtonVariant::Primary } else { ButtonVariant::Outline },
                        on_press: move |()| frame.set(DeviceFrame::Fold),
                    )
                    Button(
                        test_id: "pg-rounded-drawer-profile-square",
                        label: "Square",
                        size: ButtonSize::Sm,
                        variant: move || if frame.get() == DeviceFrame::Square { ButtonVariant::Primary } else { ButtonVariant::Outline },
                        on_press: move |()| frame.set(DeviceFrame::Square),
                    )
                }
                Row(gap: 4.0) {
                    Button(
                        test_id: "pg-rounded-drawer-edge-bottom",
                        label: "Bottom",
                        size: ButtonSize::Sm,
                        variant: move || if edge.get() == SheetEdge::Bottom { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                        on_press: move |()| edge.set(SheetEdge::Bottom),
                    )
                    Button(
                        test_id: "pg-rounded-drawer-edge-side",
                        label: "Side",
                        size: ButtonSize::Sm,
                        variant: move || if edge.get() == SheetEdge::Trailing { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                        on_press: move |()| edge.set(SheetEdge::Trailing),
                    )
                }
            }

            Node(
                style: TypedStyle::col()
                    .width_pct(100.0)
                    .max_width_px(380.0),
            ) {
                RoundedScreen(
                    test_id: "pg-rounded-drawer-screen",
                    corners: move || Some(frame.get().corners()),
                    nv_style: move || {
                        let theme = use_theme();
                        Some(
                            TypedStyle::col()
                                .width_pct(100.0)
                                .border(1.0, theme.border.default),
                        )
                    },
                ) {
                    SheetPresenter(effect: PresenterEffectConfig::CARD.with_translate_px(0.0)) {
                        Node(
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::col()
                                    .width_pct(100.0)
                                    .padding(12.0)
                                    .bg(theme.surface.subtle)
                            },
                        ) {
                            Node(
                                test_id: "pg-rounded-drawer-card",
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::col()
                                        .width_pct(100.0)
                                        .padding(18.0)
                                        .gap(12.0)
                                        .rounded_concentric_min(6.0)
                                        .bg(theme.surface.raised)
                                        .border(1.0, theme.border.default)
                                },
                            ) {
                                Col(gap: 4.0) {
                                    Text(
                                        "Workspace sharing",
                                        style: move || {
                                            let theme = use_theme();
                                            TypedStyle::new()
                                                .font_size(theme.typography.body.size)
                                                .font_weight(600)
                                                .color(theme.text.primary)
                                        },
                                    )
                                    Text(
                                        "Invite teammates or manage public link permissions for Acme Design.",
                                        style: move || {
                                            let theme = use_theme();
                                            TypedStyle::new()
                                                .font_size(theme.typography.ui.size)
                                                .color(theme.text.secondary)
                                        },
                                    )
                                }
                                Separator()
                                Col(gap: 0.0) {
                                    MemberRow(name: "Maya Lin", role: "Editor")
                                    Separator()
                                    MemberRow(name: "Daniel Park", role: "Viewer")
                                }
                                Button(
                                    test_id: "pg-rounded-drawer-open",
                                    label: "Share link",
                                    variant: ButtonVariant::Primary,
                                    on_press: move |()| open.set(true),
                                )
                            }

                            Drawer(
                                open: open,
                                edge: move || edge.get(),
                                detents: move || match edge.get() {
                                    SheetEdge::Bottom => vec![SheetDetent::Px(340.0)],
                                    _ => vec![SheetDetent::Px(320.0)],
                                },
                                title: "Share workspace",
                                close_label: "Close",
                                test_id: "pg-rounded-drawer-dialog",
                                close_test_id: "pg-rounded-drawer-close",
                                previous_focus: "pg-rounded-drawer-open",
                                on_open_change: move |next: bool| open.set(next),
                                footer: ChildrenFn::new(move || {
                                    AnyView::new(view! {
                                        Row(
                                            nv_style: TypedStyle::row()
                                                .width_pct(100.0)
                                                .justify_content(FlexJustify::FlexEnd),
                                        ) {
                                            Button(
                                                test_id: "pg-rounded-drawer-done",
                                                label: "Done",
                                                variant: ButtonVariant::Primary,
                                                on_press: move |()| open.set(false),
                                            )
                                        }
                                    })
                                }),
                            ) {
                                Node(
                                    style: TypedStyle::col()
                                        .width_pct(100.0)
                                        .padding_xy(20.0, 16.0)
                                        .gap(12.0),
                                ) {
                                    Input(
                                        test_id: "pg-rounded-drawer-link",
                                        label: "Workspace link",
                                        value: share_link,
                                        on_change: move |v: String| share_link.set(v),
                                    )
                                    Switch(
                                        test_id: "pg-rounded-drawer-public",
                                        label: "Allow anyone with the link",
                                        checked: public_link,
                                        on_change: move |on: bool| public_link.set(on),
                                    )
                                    Switch(
                                        test_id: "pg-rounded-drawer-edit",
                                        label: "Allow editing",
                                        checked: allow_edit,
                                        on_change: move |on: bool| allow_edit.set(on),
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
