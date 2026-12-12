//! Built-in interactive NodeStore + `nativeview-ui` + `TuiTableSystem` demo app for
//! `nativeview-tui-shell`.
//!
//! Exercises `PlatformLook::Terminal`, boxes, sharp/rounded borders, text wrapping, keyboard focus
//! traversal (`Tab`/`Shift+Tab`), real `NativeButton`, `NativeCheckbox`, `NativeSwitch`,
//! `Input`, `NativeSegmentedControl`, `NativeSlider`, `NativeProgress`, and `NativeStepper`
//! TUI module leaves, theme polarity toggle, and scrollable content.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{ColorRgba, ColorScheme, Dimension, SurfaceId};
use nativeview_i18n::{CalendarDate, CalendarTime};
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Overflow;
use nativeview_ui::{
    Badge, BadgeVariant, ButtonVariant, Card, CardVariant, CheckboxState, Col, ListOption,
    NativeButton, NativeCheckbox, NativeColorPicker, NativeDatePicker, NativeProgress,
    NativeSegmentedControl, NativeSlider, NativeStepper, NativeSwitch, NativeTimePicker,
    PlatformLook, Row, Select, Input, Theme, ThemeProvider,
};
use nativeview_view::{view, IntoAnyView, ReactiveSurface, ScrollProps};

/// Live theme handle connecting host-driven dark/light transitions (OSC 11 / DEC mode 2031) into
/// the in-process demo's reactive [`ThemeProvider`] and `Dark Mode` toggle with zero restart.
pub(crate) struct DemoThemeHandle {
    initial_dark: Rc<Cell<bool>>,
    signal: Rc<RefCell<Option<Signal<bool>>>>,
}

impl DemoThemeHandle {
    #[cfg(test)]
    pub(crate) fn detached() -> Self {
        Self {
            initial_dark: Rc::new(Cell::new(true)),
            signal: Rc::new(RefCell::new(None)),
        }
    }

    /// Applies a host-reported [`ColorScheme`] (`Dark` / `Light`) into the live demo surface,
    /// returning `true` when the polarity changed.
    pub(crate) fn set_color_scheme(&self, surface: &ReactiveSurface, scheme: ColorScheme) -> bool {
        let want_dark = scheme.is_dark();
        let prev = self.initial_dark.replace(want_dark);
        let sig = *self.signal.borrow();
        if let Some(dark_sig) = sig {
            surface.run_in_runtime(|| {
                if dark_sig.peek() != want_dark {
                    dark_sig.set(want_dark);
                    true
                } else {
                    false
                }
            })
        } else {
            prev != want_dark
        }
    }
}

/// Builds the live interactive TUI demo [`ReactiveSurface`] seeded with `initial_scheme`.
pub(crate) fn build_demo_surface(
    surface_id: SurfaceId,
    initial_scheme: ColorScheme,
) -> (ReactiveSurface, DemoThemeHandle) {
    let initial_dark = Rc::new(Cell::new(initial_scheme.is_dark()));
    let signal: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let init_clone = Rc::clone(&initial_dark);
    let sig_clone = Rc::clone(&signal);
    let surface = ReactiveSurface::new(surface_id, move || demo_root(init_clone, sig_clone));
    (
        surface,
        DemoThemeHandle {
            initial_dark,
            signal,
        },
    )
}

fn demo_root(
    initial_dark: Rc<Cell<bool>>,
    signal_slot: Rc<RefCell<Option<Signal<bool>>>>,
) -> impl nativeview_view::View {
    let count = Signal::new(0i32);
    let alerts_enabled = Signal::new(false);
    let dark = Signal::new(initial_dark.get());
    *signal_slot.borrow_mut() = Some(dark);
    let note = Signal::new(String::new());
    let view_mode = Signal::new("day".to_owned());
    let level = Signal::new(50.0f64);
    let qty = Signal::new(2.0f64);
    let city = Signal::new(Some("ber".to_owned()));
    let picked_date = LocalSignal::new(CalendarDate::new(2026, 12, 11).ok());
    let picked_time = LocalSignal::new(CalendarTime::new(14, 30, 0).ok());
    let picked_color = LocalSignal::new(ColorRgba::rgb(0x3B, 0x82, 0xF6));

    let mode_options = vec![
        ListOption::new("day", "Day"),
        ListOption::new("week", "Week"),
        ListOption::new("month", "Month"),
    ];
    let city_options = vec![
        ListOption::new("ber", "Berlin"),
        ListOption::new("tok", "Tokyo"),
        ListOption::new("zur", "Zurich"),
    ];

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
                                format!(
                                    "Native View TUI ({mode})  Count: {}  Mode: {}  Lvl: {:.0}%  Qty: {:.0}",
                                    count.get(),
                                    view_mode.get(),
                                    level.get(),
                                    qty.get(),
                                )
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
                        Row {
                            Input(
                                value: move || note.get(),
                                placeholder: "Type note...",
                                nv_style: move || {
                                    let is_dark = dark.get();
                                    TypedStyle::new()
                                        .width(Dimension::Points(24.0 * 8.0))
                                        .height(Dimension::Points(16.0))
                                        .padding_x(8.0)
                                        .bg(if is_dark { ColorRgba::rgb(30, 41, 59) } else { ColorRgba::rgb(255, 255, 255) })
                                        .border(1.0, if is_dark { ColorRgba::rgb(100, 116, 139) } else { ColorRgba::rgb(148, 163, 184) })
                                },
                                on_change: move |v| note.set(v),
                            )
                            NativeSegmentedControl(
                                options: mode_options,
                                value: move || Some(view_mode.get()),
                                on_change: move |v| view_mode.set(v),
                            )
                        }
                        Row {
                            NativeSlider(
                                value: move || level.get(),
                                min: 0.0,
                                max: 100.0,
                                step: 10.0,
                                nv_style: TypedStyle::new()
                                    .width(Dimension::Points(16.0 * 8.0))
                                    .height(Dimension::Points(16.0)),
                                on_change: move |v| level.set(v),
                            )
                            NativeProgress(
                                value: move || (level.get() / 100.0) as f32,
                                total: 1.0,
                                nv_style: TypedStyle::new()
                                    .width(Dimension::Points(14.0 * 8.0))
                                    .height(Dimension::Points(16.0)),
                            )
                            NativeStepper(
                                value: move || qty.get(),
                                min: 0.0,
                                max: 10.0,
                                step: 1.0,
                                on_change: move |v| qty.set(v),
                            )
                        }
                        Row {
                            Select(
                                options: city_options,
                                value: move || city.get(),
                                nv_style: TypedStyle::new().width(Dimension::Points(18.0 * 8.0)),
                                on_change: move |v| city.set(Some(v)),
                            )
                            NativeDatePicker(
                                value: move || picked_date.get(),
                                on_change: move |d| picked_date.set(d),
                            )
                            NativeTimePicker(
                                value: move || picked_time.get(),
                                use_24h: true,
                                on_change: move |t| picked_time.set(t),
                            )
                            NativeColorPicker(
                                value: move || picked_color.get(),
                                on_change: move |c| picked_color.set(c),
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
                    Text("Tab: Focus | Enter/Space: Activate | Arrows/+/-: Adjust | Esc: Quit")
                }
            }
        }
    }
}
