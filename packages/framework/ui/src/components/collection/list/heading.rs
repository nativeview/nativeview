//! The heading of a group.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::{Memo, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind};
use nativeview_view::{AriaProps, Node, Show, View};

use super::{List, Part, Stop, counted, done, roomy};
use crate::components::collection::group::{Path, Section};
use crate::components::collection::{Phrase, parts};
use crate::theme::use_theme;

/// How high a heading is.
pub(super) fn height() -> f32 {
    use_theme().scaled_control_px(44.0).max(44.0)
}

/// The heading of the group at the end of a path. All of it opens and closes the group.
///
/// `line` is where it stands. The copy that stays at the top while the group scrolls has none, and is not there for
/// screen readers.
pub(super) fn heading(list: List, path: Path, line: Option<Memo<usize>>) -> impl View {
    let (frame, table) = (list.frame, list.frame.table);
    let depth = path.len().saturating_sub(1);
    let group = Section::new(frame, &path, move || list.room());
    let has_ring = Memo::new({
        let path = path.clone();
        move || list.has_ring.get() && list.stop.with(|stop| matches!(stop, Some(Stop::Heading(at)) if *at == path))
    });
    let add_label = move || frame.say(Phrase::AddTo(&group.name()));
    let aria = match line {
        Some(_) => AriaProps::new()
            .role(AriaRole::TreeItem)
            .level(u8::try_from(depth + 1).unwrap_or(u8::MAX))
            .expanded(move || Some(if group.is_open() { AriaTriState::True } else { AriaTriState::False }))
            .label(move || group.label()),
        None => AriaProps::new().hidden(true),
    };
    let id = move || match line {
        Some(line) => list.id(line.get()),
        None => frame.id(format_args!("pinned-{depth}")),
    };
    let add_id = move || {
        Some(match line {
            Some(line) => frame.id(format_args!("add-{}", line.get())),
            None => frame.id(format_args!("pinned-add-{depth}")),
        })
    };
    let can_add = Memo::new({
        let path = path.clone();
        move || table.can_add_to(&path)
    });
    // In a gallery, people can drop a card on a group that is closed, or go past all that is in it.
    let gallery = list.cards.filter(|cards| cards.columns.is_some());
    let over = gallery.map(|cards| cards.drag.over(&path));
    let is_over = move || over.is_some_and(|over| over.get());
    // The copy at the top lies over the cards, and is no place of its own.
    let place = gallery.filter(|_| line.is_some()).map(|cards| cards.drag.place(&path, None, move || group.name()));
    let into = path.clone();
    Node::new()
        .debug_id(id)
        .test_id(id)
        .aria(aria)
        .with(line.map(|line| counted(list, line)))
        .with(place)
        .style(move || {
            let theme = use_theme();
            let (left, right) = list.sides(line.is_none());
            let style = TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(8.0)
                .width_pct(100.0)
                .min_height_px(height())
                .padding_left(left)
                .padding_right(right)
                .color(theme.text.primary)
                .font_size(theme.typography.ui.size)
                .font_weight(550)
                .cursor(CursorKind::Pointer);
            let style = match list.cards {
                // Between cards, it is only a text. Those that go below it do not shine through.
                Some(_) if is_over() => style.bg(parts::tinted(&theme)).radius(theme.radius.md),
                Some(cards) => style.bg(cards.ground.get()),
                None => {
                    let style = style.border_bottom_width(1.0).border_bottom_color(theme.border.subtle);
                    style.bg(parts::shaded(&theme, 10))
                }
            };
            if has_ring.get() { style.outline(2.0, theme.border.focus).outline_offset(-2.0) } else { style }
        })
        .on_press(move |cx| {
            cx.stop_propagation();
            list.has_ring.set(false);
            if !list.put_back() {
                list.set_open(&path, !untrack(|| group.is_open()));
            }
        })
        .child(
            // One item of the line, so that the first level has no gap more than the others.
            Node::new()
                .style(|| TypedStyle::new().flex_row().color(use_theme().text.secondary).flex_shrink(0.0))
                .child(parts::indent(depth.saturating_sub(untrack(|| list.part.with(Part::depth)))))
                .child(parts::chevron(move || list.is_rtl.get(), move || group.is_open())),
        )
        .child(group.value())
        .child(group.count())
        .child(Show::new(move || can_add.get(), move || {
            let into = into.clone();
            let add = move || {
                if !list.put_back() {
                    list.add(&into);
                }
            };
            let icon = parts::line_icon(parts::PLUS, 16.0);
            roomy(11.0, done(add.clone()), parts::button(add_id, add_label, icon, add))
        }))
        .child(Node::new().style(|| TypedStyle::new().flex_grow(1.0)))
        .child(
            Node::new()
                // A long name gets shorter before a number does.
                .style(|| {
                    TypedStyle::new()
                        .flex_row()
                        .flex_shrink(0.0)
                        .max_width_pct(60.0)
                        .justify_content(FlexJustify::FlexEnd)
                        .gap(16.0)
                        .overflow_clip()
                })
                .child(group.totals()),
        )
}
