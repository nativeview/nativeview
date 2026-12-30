//! A stage: what it is called, how many cards it has and what they add up to, and the cards.

use std::rc::Rc;

use nativeview_abi::FlexAlign;
use nativeview_reactive::{Memo, create_effect, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, ScrollSnapAlign, ScrollSnapStop};
use nativeview_view::{AriaProps, Node, Show, View};

use super::{Board, GAP, SIDE, around};
use crate::components::collection::cards::Cards;
use crate::components::collection::cards::drag::group_id;
use crate::components::collection::cards::menu::What;
use crate::components::collection::group::{Path, Section, key_of};
use crate::components::collection::list::{CARD_SIDE, List, Part, Stop, beside};
use crate::components::collection::{Phrase, parts};
use crate::theme::use_theme;

/// How high the heading of a stage is, before the scale of the text.
const HEADING: f32 = 44.0;

/// The stage of a group.
pub(super) fn lane(board: Board, path: &Path) -> impl View + use<> {
    let (frame, drag, is_narrow) = (board.frame, board.cards.drag, board.shape.is_narrow);
    let heading_line = Memo::new({
        let path = Rc::clone(path);
        move || board.lanes.with(|lanes| lanes.iter().find(|lane| lane.path == path).map_or(0, |lane| lane.heading()))
    });
    let part = Memo::new({
        let path = Rc::clone(path);
        move || {
            let lines = board.lanes.with(|lanes| lanes.iter().find(|lane| lane.path == path).map(|lane| lane.lines.clone()));
            Part::of(Rc::clone(&path), lines.unwrap_or_default())
        }
    });
    let is_over = drag.over(path);
    let ground = Memo::new(move || {
        let theme = use_theme();
        if is_over.get() {
            parts::tinted(&theme)
        } else if frame.look.get().has_boxes && !is_narrow {
            parts::shaded(&theme, 10)
        } else {
            theme.surface.base
        }
    });
    // What scrolls is as wide as the stage, so that the scrollbar stands beside the cards and not on them.
    let gutter = Memo::new(move || {
        let edges = board.edges.get();
        if is_narrow {
            (SIDE - CARD_SIDE + edges.left, SIDE - CARD_SIDE + edges.right)
        } else {
            (GAP / 2.0, GAP / 2.0)
        }
    });
    let cards = Cards { ground, gutter, ..board.cards };
    let seen = board.left.with(|left| left.seen.get(&key_of(path)).copied()).unwrap_or_default();
    let list = List::new(frame, part, board.shared, Some(cards), seen);
    let key = key_of(path);
    list.on_seen(move |seen| {
        board.left.with_mut(|left| left.seen.insert(key, seen));
    });
    let section = Section::new(frame, path, move || list.room());
    // The place where people can drop cards has the heading in it, too.
    let id = group_id(path);
    create_effect(move || {
        let scroller = list.scroller();
        let (offset, extent) = (scroller.scroll_offset().get() as f32, scroller.total_extent().get() as f32);
        let extent = extent + heading_height();
        untrack(|| drag.coord.update_container_scroll(id, 0.0, offset, 0.0, extent));
    });
    Node::new()
        .test_id(move || frame.id(format_args!("lane-{}", heading_line.get())))
        .with(drag.place(path, Some((list.scroller(), heading_height)), move || section.name()))
        .style(move || {
            let style = around().position_relative().height_pct(100.0);
            if is_narrow {
                style.scroll_snap_align(ScrollSnapAlign::Start).scroll_snap_stop(ScrollSnapStop::Always).bg(ground.get())
            } else {
                style
            }
        })
        // The stage itself, below everything in it.
        .child((!is_narrow).then(|| {
            Node::new().style(move || {
                let (left, right) = gutter.get();
                TypedStyle::new()
                    .position_absolute()
                    .inset_top_px(0.0)
                    .inset_right_px(right)
                    .inset_bottom_px(0.0)
                    .inset_left_px(left)
                    .radius(use_theme().radius.lg)
                    .bg(ground.get())
            })
        }))
        .child(
            Node::new()
                .style(move || beside(gutter, TypedStyle::new().position_relative().flex_col().flex_shrink(0.0).width_pct(100.0)))
                .child(heading(board, list, path, section, heading_line)),
        )
        .child(
            Node::new()
                .style(move || {
                    let style = around().position_relative().flex_basis_px(0.0).overflow_clip();
                    if is_narrow { style } else { style.radius(use_theme().radius.lg) }
                })
                .child(list.stage(cards)),
        )
}

fn heading_height() -> f32 {
    use_theme().scaled_control_px(HEADING).max(HEADING)
}

/// Where one stage is there at a time, its name and the number of its cards stand above all stages.
fn heading(board: Board, list: List, path: &Path, section: Section, line: Memo<usize>) -> impl View + use<> {
    let (frame, is_narrow) = (board.frame, board.shape.is_narrow);
    let id = move || frame.id(format_args!("line-{}", line.get()));
    let has_ring = Memo::new({
        let path = Rc::clone(path);
        move || {
            board.shared.has_ring.get()
                && board.shared.stop.with(|stop| matches!(stop, Some(Stop::Heading(at)) if *at == path))
        }
    });
    let into = Rc::clone(path);
    let add = Show::new(move || list.has_end(), move || {
        let into = Rc::clone(&into);
        let id = move || Some(frame.id(format_args!("add-{}", line.get())));
        let label = move || frame.say(Phrase::AddTo(&section.name()));
        parts::button(id, label, parts::line_icon(parts::PLUS, 16.0), move || list.add(&into))
    });
    let options = move || frame.id(format_args!("options-{}", line.get()));
    let more = board.cards.menus.button(What::Lane(Rc::clone(path)), options, move || section.name());
    Node::new()
        .debug_id(id)
        .test_id(id)
        .aria(
            AriaProps::new()
                .role(AriaRole::TreeItem)
                .level(1_u8)
                .expanded(AriaTriState::True)
                .label(move || section.label()),
        )
        .style(move || {
            let theme = use_theme();
            let style = TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .flex_shrink(0.0)
                .gap(8.0)
                .width_pct(100.0)
                .min_height_px(heading_height())
                .padding_left(10.0)
                .padding_right(6.0)
                .radius(theme.radius.md)
                .font_size(theme.typography.ui.size)
                .font_weight(550);
            if has_ring.get() { style.outline(2.0, theme.border.focus).outline_offset(-2.0) } else { style }
        })
        // The keys go on from where people tap.
        .on_press(move |cx| {
            cx.stop_propagation();
            board.shared.has_ring.set(false);
            untrack(|| board.all.go_to(line.get()));
        })
        .child((!is_narrow).then(|| (section.value(), section.count())))
        .child(is_narrow.then(|| section.totals()))
        .child(Node::new().style(|| TypedStyle::new().flex_grow(1.0)))
        .child((!is_narrow).then(|| section.totals()))
        .child(add)
        .child(more)
}
