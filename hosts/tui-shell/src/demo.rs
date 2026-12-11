//! Built-in interactive NodeStore + `nativeview-ui` + `TuiTableSystem` demo app for
//! `nativeview-tui-shell`.
//!
//! Exercises `PlatformLook::Terminal`, boxes, sharp/rounded borders, text wrapping, keyboard focus
//! traversal (`Tab`/`Shift+Tab`), real `NativeButton` (`nv.button`), `NativeCheckbox`
//! (`nv.checkbox`), and `NativeSwitch` (`nv.toggle`) TUI module leaves, theme polarity toggle,
//! and scrollable content (`wheel`/`PageUp`/`PageDown`/`ArrowUp`/`ArrowDown`).

use nativeview_abi::{ColorRgba, Dimension, SurfaceId};
use nativeview_reactive::Signal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Overflow;
use nativeview_ui::{
    Badge, BadgeVariant, ButtonVariant, Card, CardVariant, CheckboxState, Col, NativeButton,
    NativeCheckbox, NativeSwitch, PlatformLook, Row, Theme, ThemeProvider,
};
use nativeview_view::{view, IntoAnyView, ReactiveSurface, ScrollProps};

/// Builds the live interactive TUI demo [`ReactiveSurface`].
pub fn build_demo_surface(surface_id: SurfaceId) -> ReactiveSurface {
    ReactiveSurface::new(surface_id, demo_root)
}

fn demo_root() -> impl nativeview_view::View {
    let count = Signal::new(0i32);
    let alerts_enabled = Signal::new(false);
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
                        .color(if is_dark {
                            ColorRgba::rgb(241, 245, 249)
                        } else {
                            ColorRgba::rgb(15, 23, 42)
                        })
                        .bg(if is_dark { ColorRgba::rgb(15, 23, 42) } else { ColorRgba::rgb(241, 245, 249) })
                },
            ) {
                Card(variant: CardVariant::Outlined) {
                    Col {
                        Row {
                            Text(move || {
                                let mode = if dark.get() { "Dark" } else { "Light" };
                                format!("Native View TUI ({mode})  Count: {}", count.get())
                            })
                            Badge(label: "LIVE", variant: BadgeVariant::Accent)
                        }
                        Row {
                            NativeButton(
                                label: "Increment",
                                variant: ButtonVariant::Primary,
                                on_press: move |()| count.set(count.get() + 1),
                            )
                            NativeButton(
                                label: "Reset",
                                variant: ButtonVariant::Secondary,
                                on_press: move |()| count.set(0),
                            )
                            NativeCheckbox(
                                checked: move || if alerts_enabled.get() {
                                    CheckboxState::Checked
                                } else {
                                    CheckboxState::Unchecked
                                },
                                label: "Alerts",
                                on_change: move |v| alerts_enabled.set(v),
                            )
                            NativeSwitch(
                                checked: move || dark.get(),
                                label: "Dark Mode",
                                on_change: move |v| dark.set(v),
                            )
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
                    style: move || {
                        let is_dark = dark.get();
                        TypedStyle::new()
                            .width(Dimension::Percent(100.0))
                            .height(Dimension::Points(16.0))
                            .color(if is_dark {
                                ColorRgba::rgb(203, 213, 225)
                            } else {
                                ColorRgba::rgb(51, 65, 85)
                            })
                    },
                ) {
                    Text("Tab: Focus | Enter/Space: Activate | Wheel/PgUp/PgDn: Scroll | Esc: Quit")
                }
            }
        }
    }
}
