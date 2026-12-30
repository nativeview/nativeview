//! Small parts that every layout uses: icons, buttons, colours, totals, and what an empty collection says.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_collection_view::prelude::{Aggregate, Field, FieldType};
use nativeview_query::EntityValue;
use nativeview_reactive::Memo;
use nativeview_style::TypedStyle;
use nativeview_style::color::composite;
use nativeview_tables::tables::{AriaRole, CursorKind, WhiteSpace};
use nativeview_tables::{StylePatchExt, TextAlign};
use nativeview_view::{AriaProps, IntoAnyView, KeyedRemount, Node, Show, Text, View, use_style_env};

use super::footer::{count_in, number_in};
use super::{CollectionFrame, Phrase, cell};
use crate::IconSize;
use crate::components::control_chrome::use_is_rtl;
use crate::components::interactive::InteractionProps;
use crate::components::primitives::attributed_text::AttributedText;
use crate::components::primitives::icon::{Icon, IconSource};
use crate::theme::{Theme, use_theme};

/// How far records are moved in for every one that they are under, and groups for every group.
const INDENT: f32 = 20.0;

pub(super) const PLUS: &str = "M8 3.6v8.8M3.6 8h8.8";
pub(super) const DOWN: &str = "M4.5 6.2L8 9.8l3.5-3.6";
/// An arrow that leaves a box.
pub(super) const OPEN: &str = "M6.2 3.4H3.6v9h9V9.8M9 3.4h3.6V7M12.4 3.6L7.6 8.4";
/// Three dots.
pub(super) const MORE: &str =
    "M3.2 8a.4.4 0 1 0 .8 0a.4.4 0 1 0-.8 0M7.6 8a.4.4 0 1 0 .8 0a.4.4 0 1 0-.8 0M12 8a.4.4 0 1 0 .8 0a.4.4 0 1 0-.8 0";

/// How large something has to be for a finger.
const FINGER: f32 = 44.0;

/// How far around something small a press still means it: this far for a mouse, and as far as a finger needs.
pub(super) fn reach(size: f32, of_mouse: f32) -> f32 {
    if use_style_env().coarse_pointer { ((FINGER - size) / 2.0).max(of_mouse) } else { of_mouse }
}

/// The height of a line that people press, with the scale of the text.
pub(super) fn line_height(height: f32) -> f32 {
    let height = use_theme().scaled_control_px(height);
    if use_style_env().coarse_pointer { height.max(FINGER) } else { height }
}

/// A surface with a little of the colour of the text in it, out of 255.
pub(super) fn shaded(theme: &Theme, alpha: u8) -> ColorRgba {
    composite(theme.text.primary.with_alpha(alpha), theme.surface.base)
}

/// A surface with a little of the colour of the selection in it.
pub(super) fn tinted(theme: &Theme) -> ColorRgba {
    composite(theme.border.focus.with_alpha(if theme.is_dark() { 46 } else { 28 }), theme.surface.base)
}

/// Puts a small thing this far from the end of a line, or beyond it.
pub(super) fn at_end(style: TypedStyle, away: f32) -> TypedStyle {
    if use_is_rtl(None) { style.inset_left_px(away) } else { style.inset_right_px(away) }
}

pub(super) fn indent(depth: usize) -> impl View {
    // Deeper than this, the names would leave the column.
    let width = depth.min(8) as f32 * INDENT;
    (depth > 0).then(|| {
        Node::new().style(move || TypedStyle::new().width_px(use_theme().scaled_control_px(width)).flex_shrink(0.0))
    })
}

pub(super) fn line_icon(path: &'static str, size: f32) -> impl View {
    Icon::builder()
        .icon(IconSource::from_stroked_paths(16.0, 16.0, 1.4, &[path]))
        .size(move || IconSize::Px(use_theme().scaled_control_px(size)))
        .build()
}

/// What says which kind of values a field has.
pub(super) fn field_icon(field: &Field) -> impl View + use<> {
    let size = || IconSize::Px(use_theme().scaled_control_px(14.0));
    Icon::builder().icon(cell::icon(field)).size(size).build()
}

/// Points down while something is open, and to the side when it is closed.
pub(super) fn chevron(is_rtl: impl Fn() -> bool + 'static, is_open: impl Fn() -> bool + 'static) -> impl View {
    Node::new()
        .style(move || {
            let turned = if is_rtl() { 90.0 } else { -90.0 };
            let style = TypedStyle::new().flex_shrink(0.0).rotate(if is_open() { 0.0 } else { turned });
            if use_style_env().reduced_motion { style } else { style.transition_transform().duration_ms(160) }
        })
        .child(line_icon(DOWN, 14.0))
}

/// A small button in a line. A collection is one stop for the Tab key, so this is none, and what it does has a key.
pub(super) fn button(
    id: impl Fn() -> Option<String> + Copy + 'static,
    label: impl Fn() -> String + 'static,
    icon: impl View + 'static,
    press: impl Fn() + 'static,
) -> Node {
    Node::new()
        .debug_id(id)
        .test_id(id)
        .aria(AriaProps::new().role(AriaRole::Button).label(label))
        .style(|| {
            let theme = use_theme();
            let size = theme.scaled_control_px(22.0);
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .width_px(size)
                .min_height_px(size)
                .flex_shrink(0.0)
                .hit_outset(reach(size, 6.0))
                .radius(theme.radius.sm)
                .color(theme.text.secondary)
                .cursor(CursorKind::Pointer)
                .on_hover_with(|style| style.bg(theme.state.active).color(theme.text.primary))
        })
        .on_pointer(InteractionEvent::PointerDown, |cx| cx.stop_propagation())
        .on_press(move |cx| {
            cx.stop_propagation();
            press();
        })
        .child(icon.into_any_view())
}

/// How many records there are, and the number in that text.
pub(super) fn records(frame: CollectionFrame, count: usize) -> (String, String) {
    let number = count_in(frame, count);
    (frame.say(Phrase::Records { count, number: &number }), number)
}

/// A text with a number that stands out, for example **12** records. The language decides where in the text the number
/// is, and a text can do without it.
pub(super) fn fact(
    id: Option<String>,
    said: impl Fn() -> (String, String) + 'static,
    style: impl Fn(&Theme) -> TypedStyle + 'static,
) -> impl View {
    let runs = Memo::new(move || {
        let (text, number) = said();
        let end = text.find(&number).filter(|_| !number.is_empty()).map(|start| (start, start + number.len()));
        end.map_or_else(|| [text.clone(), String::new(), String::new()], |(start, end)| {
            [text[..start].to_owned(), number, text[end..].to_owned()]
        })
    });
    let run = move |at: usize| Text(move || runs.with(|runs| runs[at].clone()));
    let number = run(1).style(|| TypedStyle::new().font_weight(600).color(use_theme().text.primary).tabular_nums());
    AttributedText::builder()
        .test_id(id)
        .nv_style(move || {
            let theme = use_theme();
            Some(style(&theme).color(theme.text.secondary).font_weight(400).max_lines(1))
        })
        .children((run(0), number, run(2)).into_any_view())
        .build()
}

/// What an aggregate says about a field, for example `Average 12`. A sum is only its number: that is what people expect
/// below numbers.
pub(super) fn total(frame: CollectionFrame, field: &Field, aggregate: Aggregate, total: f64) -> String {
    let is_date = matches!(field.kind, FieldType::Date | FieldType::DateTime);
    let value = match aggregate {
        Aggregate::Count | Aggregate::Filled | Aggregate::Empty | Aggregate::Distinct => {
            count_in(frame, total as usize)
        }
        Aggregate::Min | Aggregate::Max if is_date => cell::text(frame, field, &EntityValue::Int(total as i64)),
        Aggregate::Sum | Aggregate::Average | Aggregate::Min | Aggregate::Max => number_in(frame, field, total),
    };
    if aggregate == Aggregate::Sum { value } else { frame.say(Phrase::Total { aggregate, value: &value }) }
}

/// Text in one line. If there is not enough room, it takes all there is, and ends in dots.
pub(super) fn one_line() -> TypedStyle {
    // A line that wraps would end after the last word that has room.
    TypedStyle::new().min_width_px(0.0).max_lines(1).white_space(WhiteSpace::NoWrap)
}

/// Text that says less than what is beside it.
pub(super) fn quiet() -> TypedStyle {
    one_line().color(use_theme().text.secondary).font_weight(400)
}

/// What a collection without records says, and how to change that. `top` is what stands above it, and `add` adds one.
pub(super) fn nothing(
    frame: CollectionFrame,
    top: impl Fn() -> f32 + 'static,
    add: impl Fn() + Copy + 'static,
) -> impl View {
    let table = frame.table;
    let error = Memo::new(move || table.view().error());
    let is_filtered = Memo::new(move || table.spec().with(|spec| spec.filter.is_some()));
    let can_add = Memo::new(move || error.with(Option::is_none) && table.rules(|rules| rules.add));
    let text = move || {
        error.with(|error| match error {
            Some(error) => frame.say(Phrase::BadView(error)),
            None if is_filtered.get() => frame.say(Phrase::NoMatch),
            None => frame.say(Phrase::Empty),
        })
    };
    let is_shown = Memo::new(move || error.with(Option::is_none));
    Node::new()
        .test_id(frame.id(format_args!("empty")))
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .position_absolute()
                .inset_top_px(top())
                .inset_right_px(0.0)
                .inset_bottom_px(0.0)
                .inset_left_px(0.0)
                .flex_col()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .gap(theme.spacing.md)
                .padding(theme.spacing.lg)
        })
        // An app has something to say about no records, but not about a view that cannot be shown.
        .child(KeyedRemount::new(move || is_shown.get(), move |is_shown: &bool| match frame.empty.filter(|_| *is_shown) {
            Some(empty) => empty.render(()),
            None => (
                Text(text).style(|| quiet().max_lines(3).text_align(TextAlign::Center)),
                Show::new(
                    move || can_add.get(),
                    move || {
                        Node::new()
                            .debug_id(frame.id(format_args!("add")))
                            .test_id(frame.id(format_args!("add")))
                            .aria(AriaProps::new().role(AriaRole::Button))
                            .with(InteractionProps::new().focusable(true).tab_index(0_i16))
                            .style(|| {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .gap(6.0)
                                    .min_height_px(line_height(32.0))
                                    .padding_xy(12.0, 0.0)
                                    .radius(theme.radius.md)
                                    .border(1.0, theme.border.default)
                                    .cursor(CursorKind::Pointer)
                                    .on_hover_with(|style| style.bg(theme.state.hover))
                                    .on_focus_visible_with(|style| style.outline(2.0, theme.border.focus))
                            })
                            .on_press(move |cx| {
                                cx.stop_propagation();
                                add();
                            })
                            .child(line_icon(PLUS, 14.0))
                            .child(Text(move || frame.say(Phrase::NewRecord)))
                    },
                ),
            )
                .into_any_view(),
        }))
}
