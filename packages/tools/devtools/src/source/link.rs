//! Links from the inspector to places in the source.

use nativeview_abi::FlexAlign;
use nativeview_engine::devtools::{ComponentUse, SourcePlace};
use nativeview_reactive::untrack;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, CursorKind, FlexWrap, Overflow, WhiteSpace};
use nativeview_view::{Node, Text, View};

use crate::palette::DevToolsPalette;
use crate::pressable::pressable;
use crate::state::DevToolsState;
use crate::{MONO_FONT, ellipsized_label};

/// `card.rs:12`, enough to recognize a place next to its full path in the accessible name.
pub(crate) fn short_place(place: &SourcePlace) -> String {
    format!("{}:{}", file_name(place), line(place))
}

fn file_name(place: &SourcePlace) -> &str {
    place.file.rsplit(['/', '\\']).next().unwrap_or(&place.file)
}

/// Only the filename stem can shrink. Keep the extension and current line
/// together even when the path or accompanying source expression is long.
fn location(node: Node, place: &SourcePlace) -> Node {
    let file = file_name(place);
    let (stem, ext) = file.split_at(file.rfind('.').unwrap_or(file.len()));
    node.child(
        Node::new()
            .style(ellipsized_label().flex_shrink(1.))
            .child(Text(stem.to_owned())),
    )
    .child(
        Node::new()
            .style(
                TypedStyle::new()
                    .flex_shrink(0.)
                    .white_space(WhiteSpace::NoWrap),
            )
            .child(Text(format!("{ext}:{}", line(place)))),
    )
}

fn location_style() -> TypedStyle {
    TypedStyle::new()
        .flex_row()
        .min_width_px(0.)
        .flex_shrink(1.)
        .align_items(FlexAlign::Center)
        .overflow(Overflow::Hidden)
}

pub(crate) fn breadcrumb_source<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: &DevToolsState,
    pal: P,
    place: &SourcePlace,
) -> Node {
    let cursor = cursor(state);
    let node = Node::new().test_id("nv-dt-source-jump").style(move || {
        location_style()
            .flex_shrink(0.)
            .max_width_pct(50.)
            .cursor(cursor)
            .font_family(MONO_FONT)
            .font_size(10.5)
            .text_color(if cursor == CursorKind::Pointer {
                pal().accent
            } else {
                pal().text_muted
            })
    });
    location(opens(node, state, place), place)
}

/// The line where `place` is now.
fn line(place: &SourcePlace) -> u32 {
    place.now.map_or(place.line, |(line, _)| line)
}

/// Makes `node` open `place` in the editor, when `nv dev` is there to do it.
fn opens(node: Node, state: &DevToolsState, place: &SourcePlace) -> Node {
    if !untrack(|| state.has_source()) {
        return node;
    }
    let label = format!("Open {}, line {}", place.file, line(place));
    let (state, place) = (state.clone(), place.clone());
    pressable(node, AriaRole::Link, label, move || {
        state.open_source(&place)
    })
}

/// The pointer over what [`opens`].
fn cursor(state: &DevToolsState) -> CursorKind {
    if untrack(|| state.has_source()) {
        CursorKind::Pointer
    } else {
        CursorKind::Default
    }
}

/// A short link such as `card.rs:12`. `more` places that also set the value are counted behind it.
pub(crate) fn place_link<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: &DevToolsState,
    pal: P,
    place: &SourcePlace,
    more: usize,
) -> impl View + use<P> {
    let mut label = short_place(place);
    if more > 0 {
        label.push_str(&format!(" +{more}"));
    }
    let cursor = cursor(state);
    let node = Node::new().style(move || {
        TypedStyle::new()
            .cursor(cursor)
            .font_family(MONO_FONT)
            .font_size(9.5)
            .text_color(pal().accent)
    });
    opens(node, state, place).child(Text(label))
}

/// One line with a label, the source text and the place: `Element  Node(class: "p-4")  card.rs:12`.
pub(crate) fn place_row<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: &DevToolsState,
    pal: P,
    test_id: String,
    label: String,
    place: &SourcePlace,
) -> impl View + use<P> {
    let cursor = cursor(state);
    let row = Node::new().test_id(test_id).style(move || {
        TypedStyle::new()
            .cursor(cursor)
            .flex_row()
            .align_items(FlexAlign::Center)
            .gap(8.0)
            .font_family(MONO_FONT)
            .font_size(10.5)
    });
    opens(row, state, place)
        .child(
            Node::new()
                .style(move || {
                    ellipsized_label()
                        .max_width_pct(50.0)
                        .text_color(pal().text_muted)
                })
                .child(Text(label)),
        )
        .child(
            Node::new()
                .style(move || ellipsized_label().flex_1().text_color(pal().text))
                .child(Text(place.code.clone().unwrap_or_default())),
        )
        .child(location(
            Node::new().style(move || location_style().max_width_pct(50.).text_color(pal().accent)),
            place,
        ))
}

/// The components around a node, outermost first. Each opens its definition.
pub(crate) fn component_path<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: &DevToolsState,
    pal: P,
    components: &[ComponentUse],
) -> impl View + use<P> {
    let mut path = Node::new().test_id("nv-dt-components").style(move || {
        TypedStyle::new()
            .flex_row()
            .flex_wrap(FlexWrap::Wrap)
            .gap(4.0)
            .font_family(MONO_FONT)
            .font_size(10.5)
            .text_color(pal().component)
    });
    for (i, component) in components.iter().enumerate() {
        // A separator belongs to the following name even when the path spans lines.
        let name = if i == 0 {
            component.name.clone()
        } else {
            format!("\u{203a} {}", component.name)
        };
        let style = ellipsized_label().max_width_pct(100.0);
        let item = if let Some(place) = &component.defined {
            opens(Node::new().style(style.cursor(cursor(state))), state, place)
        } else {
            Node::new().style(style)
        };
        path = path.child(item.child(Text(name)));
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_place_is_the_file_name_and_the_line() {
        let place = |file: &str| SourcePlace {
            file: file.into(),
            line: 7,
            col: 3,
            ..SourcePlace::default()
        };
        assert_eq!(short_place(&place("packages/ui/src/card.rs")), "card.rs:7");
        assert_eq!(short_place(&place(r"src\card.rs")), "card.rs:7");
        assert_eq!(short_place(&place("card.rs")), "card.rs:7");
        let moved = SourcePlace {
            now: Some((9, 3)),
            ..place("card.rs")
        };
        assert_eq!(short_place(&moved), "card.rs:9");
    }
}
