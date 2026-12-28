//! Compiled source for the `Drawer` and `RoundedScreen` code blocks on
//! `docs/content/guides/ui-components.mdx` and `docs/content/guides/shapes.mdx`.

use nativeview_reactive::Signal;
use nativeview_style::TypedStyle;
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, ChildrenFn, View, component, view};

// region: rounded_drawer
#[component]
pub fn ShareWorkspaceDrawer() -> impl View {
    let open = Signal::new(false);
    let public_link = Signal::new(true);

    view! {
        Button(
            label: "Share workspace",
            variant: ButtonVariant::Primary,
            on_press: move |()| open.set(true),
        )
        Drawer(
            open: open,
            edge: SheetEdge::Bottom,
            title: "Share workspace",
            on_open_change: move |next| open.set(next),
            footer: ChildrenFn::new(move || {
                AnyView::new(view! {
                    Button(
                        label: "Done",
                        variant: ButtonVariant::Primary,
                        on_press: move |()| open.set(false),
                    )
                })
            }),
        ) {
            Col(gap: 12.0) {
                Text("Anyone in your organization can open this link.")
                Switch(
                    label: "Allow link access",
                    checked: public_link,
                    on_change: move |on| public_link.set(on),
                )
            }
        }
    }
}
// endregion: rounded_drawer

// region: rounded_screen
#[component]
pub fn AccountHomeScreen() -> impl View {
    view! {
        RoundedScreen(inset_px: 12.0) {
            Node(
                style: move || {
                    let theme = use_theme();
                    TypedStyle::col()
                        .gap(8.0)
                        .padding(16.0)
                        .rounded_concentric_min(12.0)
                        .bg(theme.surface.raised)
                        .border(1.0, theme.border.default)
                },
            ) {
                Text("Account overview")
                Text(move || {
                    let corners = use_display_corner_radii();
                    if corners.is_zero() {
                        String::from("Standard rectangular window")
                    } else {
                        format!("Matched to {:.0} pt display corners", corners.max_radius())
                    }
                })
            }
        }
    }
}
// endregion: rounded_screen
