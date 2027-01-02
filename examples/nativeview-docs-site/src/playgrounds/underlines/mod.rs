//! The `underlines` demo: a link in a text, with controls for the color, the thickness, the offset
//! and the style of its underline.

use nativeview_reactive::LocalSignal;
use nativeview_store::Length;
use nativeview_style::{TypedStyle, tw};
use nativeview_tables::tables::{TextDecoration, TextDecorationStyle};
use nativeview_ui::{AttributedText, ListOption, SegmentedControl, use_theme};
use nativeview_view::{View, component, view};

use super::source::file_region;

/// The `Code` tab: the compiled `underlines` region of `snippets/styling.rs`.
pub fn underlines_source() -> String {
    let body = file_region("snippets/styling.rs", "underlines");
    format!("use nativeview_ui::prelude::AttributedText;\nuse nativeview_view::{{Text, View, component, view}};\n\n{body}")
}

/// A row of values for one property of the line.
fn choice<T: Copy + PartialEq + 'static, const N: usize>(
    test_id: &'static str,
    label: &'static str,
    current: LocalSignal<T>,
    choices: [(T, &'static str, &'static str); N],
) -> impl View {
    view! {
        Node(class: tw!("flex-col gap-1 min-w-0")) {
            Text(label, class: tw!("text-xs text-muted-foreground"))
            SegmentedControl(
                test_id: test_id,
                accessibility_label: label,
                options: choices.map(|(_, id, label)| ListOption::new(id, label)).to_vec(),
                value: move || {
                    let now = current.get();
                    choices.iter().find(|(value, ..)| *value == now).map(|(_, id, _)| (*id).to_owned())
                },
                on_change: move |next: String| {
                    if let Some((value, ..)) = choices.iter().find(|(_, id, _)| *id == next) {
                        current.set(*value);
                    }
                },
            )
        }
    }
}

#[component]
pub fn UnderlinesDemo() -> impl View {
    let colored = LocalSignal::new(true);
    let thickness = LocalSignal::new(Length::points(2.0));
    let offset = LocalSignal::new(Length::points(4.0));
    let style = LocalSignal::new(TextDecorationStyle::Solid);

    let line = move || {
        let line = TypedStyle::new()
            .text_decoration(TextDecoration::UNDERLINE)
            .text_decoration_style(style.get())
            .text_decoration_thickness(thickness.get())
            .text_underline_offset(offset.get());
        if colored.get() {
            line.text_decoration_color(use_theme().status.accent.solid)
        } else {
            line.decoration_current()
        }
    };

    view! {
        Node(test_id: "pg-underlines-root", class: tw!("flex-col items-center gap-6 w-full")) {
            Node(class: tw!("grid grid-cols-1 sm:grid-cols-2 gap-3 w-full max-w-[640px]")) {
                {choice("pg-underlines-color", "Color", colored, [
                    (true, "accent", "Accent"),
                    (false, "text", "Text color"),
                ])}
                {choice("pg-underlines-style", "Style", style, [
                    (TextDecorationStyle::Solid, "solid", "Solid"),
                    (TextDecorationStyle::Double, "double", "Double"),
                    (TextDecorationStyle::Dashed, "dashed", "Dashed"),
                    (TextDecorationStyle::Wavy, "wavy", "Wavy"),
                ])}
                {choice("pg-underlines-thickness", "Thickness", thickness, [
                    (Length::AUTO, "auto", "Auto"),
                    (Length::points(1.0), "1", "1"),
                    (Length::points(2.0), "2", "2"),
                    (Length::points(4.0), "4", "4"),
                ])}
                {choice("pg-underlines-offset", "Offset", offset, [
                    (Length::AUTO, "auto", "Auto"),
                    (Length::points(2.0), "2", "2"),
                    (Length::points(4.0), "4", "4"),
                    (Length::points(8.0), "8", "8"),
                ])}
            }
            AttributedText(nv_style: TypedStyle::new().width_pct(100.0).max_width_px(420.0).line_height_px(32.0)) {
                Text("Before you travel, read ")
                Text("the packing list for a long trip", test_id: "pg-underlines-link", style: line)
                Text(" and check your passport.")
            }
        }
    }
}
