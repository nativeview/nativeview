//! Shared `view!` UI for the standalone `nativeview-shortcuts` showcase.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_shortcuts::PlatformKeyStyle;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Display;
use nativeview_ui::{
    ShortcutHint, ShortcutProvider, ShortcutScope, NativeTextInput, use_shortcut,
};
use nativeview_view::{View, component, view};

use crate::state::{
    ITEMS, format_hint, spec_close_palette, spec_next_item, spec_prev_item, spec_run_command,
    spec_save, spec_toggle_help, spec_toggle_palette,
};

/// Stable `test_id` for the root surface container.
pub const SHORTCUTS_SURFACE: &str = "shortcuts-surface";

#[derive(Clone, Copy)]
struct ShowcaseSignals {
    selected: LocalSignal<usize>,
    save_count: LocalSignal<u32>,
    command_count: LocalSignal<u32>,
    palette_open: LocalSignal<bool>,
    show_help: LocalSignal<bool>,
    preview_style: LocalSignal<PlatformKeyStyle>,
    last_event: LocalSignal<String>,
    notes: LocalSignal<String>,
}

fn card_style(bg: ColorRgba, border: ColorRgba) -> TypedStyle {
    TypedStyle::new()
        .flex_col()
        .gap(10.0)
        .padding(14.0)
        .bg(bg)
        .border(1.0, border)
        .radius(10.0)
}

fn pill_style(active: bool) -> TypedStyle {
    let bg = if active {
        ColorRgba::rgb(14, 116, 144)
    } else {
        ColorRgba::rgb(30, 41, 59)
    };
    let border = if active {
        ColorRgba::rgb(56, 189, 248)
    } else {
        ColorRgba::rgb(71, 85, 105)
    };
    TypedStyle::new()
        .flex_row()
        .align_items(FlexAlign::Center)
        .padding_xy(10.0, 6.0)
        .bg(bg)
        .border(1.0, border)
        .radius(6.0)
        .color(ColorRgba::rgb(248, 250, 252))
        .font_size(12.0)
        .font_weight(600)
}

fn badge_style() -> TypedStyle {
    TypedStyle::new()
        .padding_xy(7.0, 3.0)
        .bg(ColorRgba::rgb(15, 23, 42))
        .border(1.0, ColorRgba::rgb(71, 85, 105))
        .radius(5.0)
        .color(ColorRgba::rgb(56, 189, 248))
        .font_size(12.0)
        .font_weight(700)
}

#[component]
fn GlobalBindings(signals: ShowcaseSignals) -> impl View {
    use_shortcut(spec_toggle_palette(), move || {
        let next = !signals.palette_open.peek();
        signals.palette_open.set(next);
        signals.last_event.set(if next {
            "Opened Command Palette (modal barrier active)".to_string()
        } else {
            "Closed Command Palette".to_string()
        });
    });

    use_shortcut(spec_save(), move || {
        let next = signals.save_count.peek().saturating_add(1);
        signals.save_count.set(next);
        signals
            .last_event
            .set(format!("Saved workspace (#{next}) — preventDefault active"));
    });

    use_shortcut(spec_next_item(), move || {
        let cur = signals.selected.peek();
        let next = (cur + 1) % ITEMS.len();
        signals.selected.set(next);
        signals
            .last_event
            .set(format!("Moved selection down -> {}", ITEMS[next]));
    });

    use_shortcut(spec_prev_item(), move || {
        let cur = signals.selected.peek();
        let next = (cur + ITEMS.len() - 1) % ITEMS.len();
        signals.selected.set(next);
        signals
            .last_event
            .set(format!("Moved selection up -> {}", ITEMS[next]));
    });

    use_shortcut(spec_toggle_help(), move || {
        let next = !signals.show_help.peek();
        signals.show_help.set(next);
        signals.last_event.set(if next {
            "Expanded shortcut legend".to_string()
        } else {
            "Collapsed shortcut legend".to_string()
        });
    });

    view! {
        Node(style: TypedStyle::new().display(Display::None))
    }
}

#[component]
fn PaletteBindings(signals: ShowcaseSignals) -> impl View {
    use_shortcut(spec_close_palette(), move || {
        signals.palette_open.set(false);
        signals
            .last_event
            .set("Closed Command Palette via Escape".to_string());
    });

    use_shortcut(spec_run_command(), move || {
        let item = ITEMS[signals.selected.peek()];
        let next = signals.command_count.peek().saturating_add(1);
        signals.command_count.set(next);
        signals.palette_open.set(false);
        signals
            .last_event
            .set(format!("Executed command #{next} on {item}"));
    });

    let open = signals.palette_open;
    let selected = signals.selected;

    view! {
        Node(
            test_id: "palette-banner",
            style: move || {
                if open.get() {
                    card_style(ColorRgba::rgb(17, 24, 39), ColorRgba::rgb(56, 189, 248))
                } else {
                    TypedStyle::new().display(Display::None)
                }
            },
        ) {
            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .justify_content(FlexJustify::SpaceBetween)
                    .align_items(FlexAlign::Center),
            ) {
                Text(
                    "Command Palette (Priority 100 Modal Barrier — J/K blocked)",
                    style: TypedStyle::new()
                        .color(ColorRgba::rgb(56, 189, 248))
                        .font_size(13.0)
                        .font_weight(700),
                )
                Node(
                    test_id: "btn-close-palette",
                    style: pill_style(false),
                    on_press: move |_| {
                        signals.palette_open.set(false);
                        signals.last_event.set("Closed Command Palette via button".to_string());
                    },
                ) {
                    Text("Close (Esc)")
                }
            }
            Text(
                move || {
                    format!(
                        "Target: {} — press Primary+Enter to run, Escape to dismiss.",
                        ITEMS[selected.get()]
                    )
                },
                style: TypedStyle::new().color(ColorRgba::rgb(203, 213, 225)).font_size(12.0),
            )
        }
    }
}

#[component]
fn WorkspaceItemRow(idx: usize, signals: ShowcaseSignals) -> impl View {
    let label = ITEMS[idx];
    let selected = signals.selected;
    let last_event = signals.last_event;

    view! {
        Node(
            test_id: format!("item-{idx}"),
            style: move || {
                let is_sel = selected.get() == idx;
                TypedStyle::new()
                    .flex_row()
                    .justify_content(FlexJustify::SpaceBetween)
                    .align_items(FlexAlign::Center)
                    .padding_xy(12.0, 8.0)
                    .bg(if is_sel {
                        ColorRgba::rgb(30, 58, 138)
                    } else {
                        ColorRgba::rgb(15, 23, 42)
                    })
                    .border(
                        1.0,
                        if is_sel {
                            ColorRgba::rgb(56, 189, 248)
                        } else {
                            ColorRgba::rgb(51, 65, 85)
                        },
                    )
                    .radius(8.0)
            },
            on_press: move |_| {
                selected.set(idx);
                last_event.set(format!("Clicked {label}"));
            },
        ) {
            Text(
                label,
                style: TypedStyle::new()
                    .color(ColorRgba::rgb(248, 250, 252))
                    .font_size(13.0)
                    .font_weight(500),
            )
            Text(
                move || if selected.get() == idx { "ACTIVE" } else { "" },
                style: TypedStyle::new()
                    .color(ColorRgba::rgb(56, 189, 248))
                    .font_size(11.0)
                    .font_weight(700),
            )
        }
    }
}

/// Root interactive view for the `nativeview-shortcuts` showcase.
#[component]
pub fn ShowcaseApp(#[prop(optional, strip_option)] platform: Option<PlatformKeyStyle>) -> impl View {
    let resolved_platform = platform.unwrap_or_else(PlatformKeyStyle::current_compile_target);
    let signals = ShowcaseSignals {
        selected: LocalSignal::new(0usize),
        save_count: LocalSignal::new(0u32),
        command_count: LocalSignal::new(0u32),
        palette_open: LocalSignal::new(false),
        show_help: LocalSignal::new(true),
        preview_style: LocalSignal::new(resolved_platform),
        last_event: LocalSignal::new(
            "Ready — press Primary+S, Primary+K, J, K, or Shift+?".to_string(),
        ),
        notes: LocalSignal::new("Type here: J/K stays text, Primary+S still saves".to_string()),
    };

    let root_style = TypedStyle::new()
        .flex_col()
        .gap(12.0)
        .padding(18.0)
        .width_px(720.0)
        .bg(ColorRgba::rgb(15, 23, 42))
        .border(1.0, ColorRgba::rgb(51, 65, 85))
        .radius(14.0);

    let row_style = TypedStyle::new()
        .flex_row()
        .gap(8.0)
        .align_items(FlexAlign::Center);

    let selected = signals.selected;
    let save_count = signals.save_count;
    let command_count = signals.command_count;
    let palette_open = signals.palette_open;
    let show_help = signals.show_help;
    let preview_style = signals.preview_style;
    let last_event = signals.last_event;
    let notes = signals.notes;

    view! {
        ShortcutProvider(platform: resolved_platform) {
            GlobalBindings(signals: signals)
            Node(test_id: SHORTCUTS_SURFACE, style: root_style) {
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center),
                ) {
                    Text(
                        "NativeView Shortcuts Showcase",
                        style: TypedStyle::new()
                            .color(ColorRgba::rgb(248, 250, 252))
                            .font_size(18.0)
                            .font_weight(700),
                    )
                    Node(style: row_style.clone()) {
                        Node(
                            test_id: "style-apple",
                            style: move || pill_style(preview_style.get() == PlatformKeyStyle::Apple),
                            on_press: move |_| preview_style.set(PlatformKeyStyle::Apple),
                        ) {
                            Text("Apple Hints")
                        }
                        Node(
                            test_id: "style-standard",
                            style: move || pill_style(preview_style.get() == PlatformKeyStyle::Standard),
                            on_press: move |_| preview_style.set(PlatformKeyStyle::Standard),
                        ) {
                            Text("Standard Hints")
                        }
                        Node(
                            test_id: "btn-toggle-palette",
                            style: move || pill_style(palette_open.get()),
                            on_press: move |_| {
                                let next = !palette_open.peek();
                                palette_open.set(next);
                                last_event.set(if next {
                                    "Opened Command Palette via button".to_string()
                                } else {
                                    "Closed Command Palette via button".to_string()
                                });
                            },
                        ) {
                            Text("Palette")
                        }
                    }
                }

                ShortcutScope(priority: 100i16, active: palette_open, blocks_lower_scopes: true) {
                    PaletteBindings(signals: signals)
                }

                Node(style: card_style(ColorRgba::rgb(30, 41, 59), ColorRgba::rgb(51, 65, 85))) {
                    Text(
                        "Workspace Items (navigate with J / K outside text inputs)",
                        style: TypedStyle::new()
                            .color(ColorRgba::rgb(148, 163, 184))
                            .font_size(12.0)
                            .font_weight(600),
                    )
                    WorkspaceItemRow(idx: 0usize, signals: signals)
                    WorkspaceItemRow(idx: 1usize, signals: signals)
                    WorkspaceItemRow(idx: 2usize, signals: signals)
                    WorkspaceItemRow(idx: 3usize, signals: signals)
                }

                Node(style: card_style(ColorRgba::rgb(30, 41, 59), ColorRgba::rgb(51, 65, 85))) {
                    Text(
                        "TextInput Isolation (Primary+S / Primary+K fire; bare J / K remain typing)",
                        style: TypedStyle::new()
                            .color(ColorRgba::rgb(148, 163, 184))
                            .font_size(12.0)
                            .font_weight(600),
                    )
                    NativeTextInput(
                        value: notes,
                        test_id: "notes-input",
                        placeholder: "Try typing j or k here...",
                        on_change: move |next: String| notes.set(next),
                        nv_style: TypedStyle::new()
                            .height_px(38.0)
                            .padding_xy(10.0, 8.0)
                            .bg(ColorRgba::rgb(15, 23, 42))
                            .border(1.0, ColorRgba::rgb(71, 85, 105))
                            .radius(8.0)
                            .color(ColorRgba::rgb(248, 250, 252))
                            .font_size(13.0),
                    )
                }

                Node(
                    test_id: "legend-card",
                    style: move || {
                        if show_help.get() {
                            card_style(ColorRgba::rgb(30, 41, 59), ColorRgba::rgb(51, 65, 85))
                        } else {
                            TypedStyle::new().display(Display::None)
                        }
                    },
                ) {
                    Node(style: row_style.clone()) {
                        Text(
                            "Palette:",
                            style: TypedStyle::new().color(ColorRgba::rgb(148, 163, 184)).font_size(12.0),
                        )
                        Text(
                            move || format_hint(spec_toggle_palette(), preview_style.get()),
                            test_id: "hint-palette",
                            style: badge_style(),
                        )
                        Text(
                            "Save:",
                            style: TypedStyle::new().color(ColorRgba::rgb(148, 163, 184)).font_size(12.0),
                        )
                        Text(
                            move || format_hint(spec_save(), preview_style.get()),
                            test_id: "hint-save",
                            style: badge_style(),
                        )
                        Text(
                            "Active Host Badge:",
                            style: TypedStyle::new().color(ColorRgba::rgb(148, 163, 184)).font_size(12.0),
                        )
                        ShortcutHint(
                            spec: spec_toggle_palette(),
                            test_id: "host-hint-palette",
                            nv_style: badge_style(),
                        )
                    }
                }

                Node(
                    test_id: "telemetry-bar",
                    style: TypedStyle::new()
                        .flex_row()
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center)
                        .padding_xy(12.0, 8.0)
                        .bg(ColorRgba::rgb(2, 6, 23))
                        .border(1.0, ColorRgba::rgb(51, 65, 85))
                        .radius(8.0),
                ) {
                    Text(
                        move || {
                            format!(
                                "Selected: {} | Saves: {} | Commands: {} | Palette: {}",
                                selected.get(),
                                save_count.get(),
                                command_count.get(),
                                if palette_open.get() { "OPEN" } else { "CLOSED" }
                            )
                        },
                        test_id: "telemetry-counts",
                        style: TypedStyle::new()
                            .color(ColorRgba::rgb(56, 189, 248))
                            .font_size(12.0)
                            .font_weight(600),
                    )
                    Text(
                        move || last_event.get(),
                        test_id: "telemetry-last",
                        style: TypedStyle::new()
                            .color(ColorRgba::rgb(148, 163, 184))
                            .font_size(12.0),
                    )
                }
            }
        }
    }
}
