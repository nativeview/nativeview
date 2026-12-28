//! Floating concentric `Drawer` and `RoundedScreen` showcase: displays the live host
//! `DisplayCornerRadii`, nests a concentric card inside `RoundedScreen`, and opens real bottom,
//! trailing side, and Liquid Glass floating drawers with a pinned footer.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    use_display_corner_radii, use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
    Col, Drawer, RoundedScreen, Row, Separator, SheetDetent, SheetEdge, SheetVariant, Switch,
};
use nativeview_view::{component, view, AnyView, ChildrenFn, Prop, View};

use crate::i18n_copy::copy;
use crate::sections::{tv_focus_group, DemoStage};

#[component]
pub(super) fn RoundedDrawerStage(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let open = LocalSignal::new(false);
    let edge = LocalSignal::new(SheetEdge::Bottom);
    let glass = LocalSignal::new(false);
    let opener = LocalSignal::new("ks-rounded-drawer-bottom");
    let link_access = LocalSignal::new(true);
    let allow_edit = LocalSignal::new(false);

    let open_drawer = move |next_edge: SheetEdge, is_glass: bool, trigger_id: &'static str| {
        edge.set(next_edge);
        glass.set(is_glass);
        opener.set(trigger_id);
        open.set(true);
    };

    view! {
        DemoStage(
            test_id: "ks-rounded-drawer-card",
            title: move || Some(copy("Rounded Drawer & Screen", pseudo.get())),
            description: "Floating concentric Drawer matched to live hardware display corners, paired with a RoundedScreen concentric preview and pinned footer.",
        ) {
            Node(
                style: TypedStyle::row()
                    .width_pct(100.0)
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(8.0),
            ) {
                Node(test_id: "ks-rounded-drawer-corners-readout") {
                    Text(
                        move || {
                            let c = use_display_corner_radii();
                            let curve = if c.is_zero() {
                                "Square"
                            } else if c.is_continuous() {
                                "Continuous"
                            } else {
                                "Circular"
                            };
                            format!(
                                "Display corners: TL {:.0} · TR {:.0} · BR {:.0} · BL {:.0} pt ({curve})",
                                c.top_left, c.top_right, c.bottom_right, c.bottom_left,
                            )
                        },
                        class: "text-xs text-muted-foreground",
                    )
                }
                Badge(
                    label: move || {
                        let c = use_display_corner_radii();
                        if c.is_zero() {
                            String::from("0 pt display")
                        } else {
                            format!("{:.0} pt max", c.max_radius())
                        }
                    },
                    variant: BadgeVariant::Neutral,
                )
            }

            RoundedScreen(
                test_id: "ks-rounded-screen-preview",
                inset_px: 12.0,
                nv_style: move || {
                    let t = use_theme();
                    let mut st = TypedStyle::col()
                        .width_pct(100.0)
                        .bg(t.surface.subtle)
                        .border(1.0, t.border.default);
                    if use_display_corner_radii().is_zero() {
                        st = st.radius(t.radius.lg);
                    }
                    Some(st)
                },
            ) {
                Node(
                    style: move || {
                        let t = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(14.0)
                            .gap(6.0)
                            .rounded_concentric_min(12.0)
                            .bg(t.surface.raised)
                            .border(1.0, t.border.default)
                    },
                ) {
                    Text(move || copy("Concentric Screen Card", pseudo.get()), class: "text-sm font-semibold text-foreground")
                    Text(
                        "Nested inside RoundedScreen with rounded_concentric_min(12.0) so inner corners follow the host bezel automatically.",
                        class: "text-xs text-muted-foreground",
                    )
                }
            }

            Node(
                with: tv_focus_group("ks-rounded-drawer-shelf"),
                style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(8.0),
            ) {
                Button(
                    id: "ks-rounded-drawer-bottom",
                    test_id: "ks-rounded-drawer-bottom",
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Sm,
                    on_press: move |()| open_drawer(SheetEdge::Bottom, false, "ks-rounded-drawer-bottom"),
                ) {
                    Text(move || copy("Bottom Drawer", pseudo.get()))
                }
                Button(
                    id: "ks-rounded-drawer-side",
                    test_id: "ks-rounded-drawer-side",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| open_drawer(SheetEdge::Trailing, false, "ks-rounded-drawer-side"),
                ) {
                    Text(move || copy("Side Drawer", pseudo.get()))
                }
                Button(
                    id: "ks-rounded-drawer-glass",
                    test_id: "ks-rounded-drawer-glass",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |()| open_drawer(SheetEdge::Bottom, true, "ks-rounded-drawer-glass"),
                ) {
                    Text(move || copy("Liquid Glass Drawer", pseudo.get()))
                }
            }
        }

        Drawer(
            test_id: "ks-rounded-drawer-sheet",
            open: open,
            edge: edge,
            variant: move || if glass.get() { SheetVariant::Glass } else { SheetVariant::Surface },
            detents: move || match edge.get() {
                SheetEdge::Bottom => vec![SheetDetent::FitContent],
                _ => vec![SheetDetent::Px(320.0)],
            },
            previous_focus: move || Some(opener.get()),
            title: move || {
                if glass.get() {
                    Some(copy("Liquid Glass Drawer", pseudo.get()))
                } else if edge.get() == SheetEdge::Trailing {
                    Some(copy("Side Drawer", pseudo.get()))
                } else {
                    Some(copy("Workspace Sharing", pseudo.get()))
                }
            },
            close_label: "Close",
            close_test_id: "ks-rounded-drawer-close",
            on_open_change: move |next: bool| open.set(next),
            on_close: move |()| open.set(false),
            footer: ChildrenFn::new(move || {
                AnyView::new(view! {
                    Row(nv_style: TypedStyle::row().width_pct(100.0).justify_content(FlexJustify::FlexEnd)) {
                        Button(
                            test_id: "ks-rounded-drawer-done",
                            label: "Done",
                            variant: ButtonVariant::Primary,
                            size: ButtonSize::Sm,
                            on_press: move |()| open.set(false),
                        )
                    }
                })
            }),
        ) {
            Col(
                gap: 12.0,
                nv_style: TypedStyle::col().width_pct(100.0).padding_xy(20.0, 16.0),
            ) {
                Text(
                    "Floating inset geometry hugs live display corners concentrically and keeps the footer clear of home indicators and browser toolbars.",
                    class: "text-xs text-muted-foreground",
                )
                Separator()
                Switch(
                    test_id: "ks-rounded-drawer-link-switch",
                    label: "Allow organization link access",
                    checked: link_access,
                    on_change: move |on: bool| link_access.set(on),
                )
                Switch(
                    test_id: "ks-rounded-drawer-edit-switch",
                    label: "Allow editing",
                    checked: allow_edit,
                    on_change: move |on: bool| allow_edit.set(on),
                )
            }
        }
    }
}
