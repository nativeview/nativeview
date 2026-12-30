//! The stages that people have hidden, at the end of the board. A tap brings one back, and a card can be dropped on it.

use std::rc::Rc;

use nativeview_abi::FlexAlign;
use nativeview_reactive::{Memo, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind, Overflow};
use nativeview_view::{AriaProps, ForKeyed, Node, Text, View};
use nativeview_virtual_list::ItemKey;

use super::{Board, GAP};
use crate::components::collection::group::{Path, Section, key_of};
use crate::components::collection::list::Stop;
use crate::components::collection::{Phrase, parts};
use crate::components::interactive::{active_bg, hover_bg};
use crate::theme::use_theme;

pub(super) fn tray(board: Board) -> impl View {
    let frame = board.frame;
    let keys = move || board.closed.with(|closed| closed.iter().map(|lane| key_of(&lane.path)).collect::<Vec<_>>());
    let path = move |key: ItemKey| {
        let closed = untrack(|| board.closed.get());
        closed.iter().map(|lane| &lane.path).find(|path| key_of(path) == key).cloned()
    };
    Node::new()
        .test_id(frame.id(format_args!("tray")))
        .style(|| {
            TypedStyle::new()
                .flex_col()
                .gap(2.0)
                .width_pct(100.0)
                .height_pct(100.0)
                .padding_xy(GAP / 2.0, 0.0)
                .overflow_y(Overflow::Auto)
        })
        .child(Text(move || frame.say(Phrase::Hidden)).style(|| {
            let theme = use_theme();
            TypedStyle::new()
                .padding_xy(8.0, 14.0)
                .color(theme.text.secondary)
                .font_size(theme.typography.label.size)
                .font_weight(500)
        }))
        .child(ForKeyed::new(keys, move |key: ItemKey| path(key).map(|path| hidden(board, path))))
}

fn hidden(board: Board, path: Path) -> impl View {
    let (frame, drag) = (board.frame, board.cards.drag);
    let section = Section::new(frame, &path, move || board.all.room());
    let line = Memo::new({
        let path = Rc::clone(&path);
        move || board.closed.with(|closed| closed.iter().find(|lane| lane.path == path).map_or(0, |lane| lane.heading()))
    });
    let has_ring = Memo::new({
        let path = Rc::clone(&path);
        move || {
            board.shared.has_ring.get()
                && board.shared.stop.with(|stop| matches!(stop, Some(Stop::Heading(at)) if *at == path))
        }
    });
    let is_over = Memo::new({
        let path = Rc::clone(&path);
        move || drag.is_over(&path)
    });
    let id = move || frame.id(format_args!("line-{}", line.get()));
    let place = drag.place(&path, None, move || section.name());
    Node::new()
        .debug_id(id)
        .test_id(id)
        .aria(
            AriaProps::new()
                .role(AriaRole::TreeItem)
                .level(1_u8)
                .expanded(AriaTriState::False)
                .label(move || section.label()),
        )
        .with(place)
        .style(move || {
            let theme = use_theme();
            let base = if is_over.get() { parts::tinted(&theme) } else { theme.surface.base };
            let (hover, active) = (hover_bg(&theme, base), active_bg(&theme, base));
            let style = TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(8.0)
                .width_pct(100.0)
                .min_height_px(parts::line_height(36.0))
                .padding_xy(8.0, 0.0)
                .radius(theme.radius.md)
                .bg(base)
                .cursor(CursorKind::Pointer)
                .font_size(theme.typography.ui.size)
                .on_hover_with(|style| style.bg(hover))
                .on_active_with(|style| style.bg(active));
            if has_ring.get() { style.outline(2.0, theme.border.focus).outline_offset(-2.0) } else { style }
        })
        .on_press(move |cx| {
            cx.stop_propagation();
            board.shared.has_ring.set(false);
            board.all.set_open(&path, true);
        })
        .child(section.value())
        .child(section.count())
        .child(Node::new().style(|| TypedStyle::new().flex_grow(1.0)))
        .child(section.totals())
}
