//! Built-in interactive NodeStore + `nativeview-ui` demo app for `nativeview-tui-shell`.
//!
//! Exercises boxes, sharp/rounded borders, text wrapping, opacity, keyboard focus traversal
//! (`Tab`/`Shift+Tab` + focus rings), button presses (`Enter`/`Space`/mouse click), theme
//! polarity toggle, and scrollable content (`wheel`/`PageUp`/`PageDown`/`ArrowUp`/`ArrowDown`).

use nativeview_abi::{ColorRgba, Dimension, SurfaceId};
use nativeview_reactive::Signal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Overflow;
use nativeview_ui::{
    Badge, BadgeVariant, Button, ButtonVariant, Card, CardVariant, Col, PlatformLook, Row, Theme,
    ThemeProvider,
};
use nativeview_view::{view, IntoAnyView, ReactiveSurface, ScrollProps};

/// Builds the live M1 demo [`ReactiveSurface`].
pub fn build_demo_surface(surface_id: SurfaceId) -> ReactiveSurface {
    ReactiveSurface::new(surface_id, demo_root)
}

fn demo_root() -> impl nativeview_view::View {
    let count = Signal::new(0i32);
    let dark = Signal::new(true);

    let items: Vec<String> = (1..=16)
        .map(|i| format!("Row {i:02} — NodeStore layout + compositor cell replay"))
        .collect();

    view! {
        ThemeProvider(theme: move || {
            let base = if dark.get() { Theme::DARK } else { Theme::LIGHT };
            base.with_platform_look(PlatformLook::Terminal)
        }) {
            Node(
                test_id: "tui-demo-root",
                style: move || {
                    let is_dark = dark.get();
                    TypedStyle::new()
                        .flex_col()
                        .width(Dimension::Percent(100.0))
                        .height(Dimension::Percent(100.0))
                        .padding(16.0)
                        .gap(16.0)
                        .bg(if is_dark { ColorRgba::rgb(15, 23, 42) } else { ColorRgba::rgb(241, 245, 249) })
                },
            ) {
                Card(variant: CardVariant::Outlined) {
                    Col {
                        Row {
                            Text(move || {
                                let mode = if dark.get() { "Dark" } else { "Light" };
                                format!("Native View TUI M1 ({mode})  Count: {}", count.get())
                            })
                            Badge(label: "LIVE", variant: BadgeVariant::Accent)
                        }
                        Row {
                            Button(
                                variant: ButtonVariant::Primary,
                                on_press: move |()| count.set(count.get() + 1),
                            ) {
                                "Increment"
                            }
                            Button(
                                variant: ButtonVariant::Secondary,
                                on_press: move |()| count.set(0),
                            ) {
                                "Reset"
                            }
                            Button(
                                variant: ButtonVariant::Ghost,
                                on_press: move |()| dark.set(!dark.get()),
                            ) {
                                "Toggle Theme"
                            }
                        }
                    }
                }
                Node(
                    test_id: "tui-demo-scroll",
                    style: move || {
                        let is_dark = dark.get();
                        TypedStyle::new()
                            .flex_col()
                            .flex_grow(1.0)
                            .width(Dimension::Percent(100.0))
                            .padding(16.0)
                            .bg(if is_dark { ColorRgba::rgb(24, 33, 52) } else { ColorRgba::rgb(255, 255, 255) })
                            .border(1.0, if is_dark { ColorRgba::rgb(100, 116, 139) } else { ColorRgba::rgb(148, 163, 184) })
                            .border_radius(8.0)
                            .overflow(Overflow::Scroll)
                    },
                    with: ScrollProps::new(),
                ) {
                    {items.into_iter().map(|line| {
                        view! {
                            Node(
                                style: TypedStyle::new()
                                    .width(Dimension::Percent(100.0))
                                    .height(Dimension::Points(16.0)),
                            ) {
                                Text(line)
                            }
                        }
                        .into_any_view()
                    }).collect::<Vec<_>>()}
                }
                Node(
                    test_id: "tui-demo-footer",
                    style: TypedStyle::new()
                        .width(Dimension::Percent(100.0))
                        .height(Dimension::Points(16.0)),
                ) {
                    Text("Tab: Focus | Enter: Activate | Wheel/PgUp/PgDn: Scroll | Esc: Quit")
                }
            }
        }
    }
}
