//! The names of the stages, where one stage is there at a time. The line below them follows the finger from name to name.

use std::rc::Rc;

use nativeview_abi::FlexAlign;
use nativeview_reactive::{Memo, StoredValue, create_effect, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind};
use nativeview_tables::StylePatchExt;
use nativeview_view::{AriaProps, IntoAnyView, KeyedRemount, ModifierList, Node, View};
use nativeview_virtual_list::{
    AriaConfig, Axis, ItemKey, RecycledSlot, ScrollAlign, VirtualList, VirtualListController, VirtualListControllerConfig,
};

use super::{Board, Lane, SIDE, direction, filled, row};
use crate::components::collection::group::{Path, Section, key_of};
use crate::components::collection::parts;
use crate::components::interactive::{active_bg, hover_bg};
use crate::theme::use_theme;

/// How high the names are, before the scale of the text.
const HEIGHT: f32 = 44.0;
/// Room beside each of them.
const ROOM: f32 = 10.0;
/// How wide most of them are.
const WIDTH: f32 = 96.0;

pub(super) fn names(board: Board) -> impl View {
    let (frame, drag, is_rtl) = (board.frame, board.cards.drag, board.shape.is_rtl);
    // Those that people have hidden come last.
    let paths = Memo::new(move || {
        let path = |lane: &Lane| Rc::clone(&lane.path);
        board.lanes.with(|open| board.closed.with(|closed| open.iter().chain(&**closed).map(path).collect::<Rc<[_]>>()))
    });
    let scroller = VirtualListController::new(VirtualListControllerConfig {
        padding_start: SIDE - ROOM,
        padding_end: SIDE - ROOM,
        ..row(is_rtl, WIDTH)
    });
    create_effect(move || {
        let count = paths.with(|paths| paths.len());
        untrack(|| scroller.replace_items(count));
    });
    // The name of the stage that people see stays in sight, also when they swipe.
    let current = Memo::new(move || board.first());
    create_effect(move || {
        let at = current.get();
        paths.with(|_| ());
        untrack(|| scroller.scroll_to_index(at, ScrollAlign::Center));
    });
    // A card that people hold over a name for a moment opens the stage, so that they can put it between others there.
    drag.shows(move |path| {
        if let Some(at) = board.lane_of(path) {
            board.show(at);
        }
    });
    let aria = AriaProps::new().role(AriaRole::TabList).label(move || frame.label());
    let key = move |at: usize| untrack(|| paths.with(|paths| paths.get(at).map_or(ItemKey::from_u64(0), key_of)));
    Node::new()
        .style(|| {
            let theme = use_theme();
            TypedStyle::new()
                .position_relative()
                .width_pct(100.0)
                .flex_shrink(0.0)
                .height_px(height())
                .border_bottom_width(1.0)
                .border_bottom_color(theme.border.subtle)
        })
        .child(
            Node::new().style(filled).child(
                VirtualList::builder()
                    .controller(scroller)
                    .axis(Axis::Horizontal)
                    .direction(direction(is_rtl))
                    .test_id(frame.id(format_args!("names")))
                    .aria(AriaConfig::new().set_semantics(false))
                    .keyboard_navigation(false)
                    .get_key(key)
                    .render_recycled_item(move |slot: RecycledSlot| {
                        let last = StoredValue::new(None::<Path>);
                        let path = Memo::new(move || {
                            if slot.active.get() {
                                last.set(paths.with(|paths| paths.get(slot.index.get()).cloned()));
                            }
                            last.get()
                        });
                        KeyedRemount::new(move || path.get(), move |path: &Option<Path>| {
                            path.as_ref().map(|path| name(board, path))
                        })
                        .into_any_view()
                    })
                    .with(ModifierList::new().with(aria).with(drag.row(scroller, is_rtl, true, true)))
                    .nv_style(|| Some(TypedStyle::new().height_pct(100.0)))
                    .build(),
            ),
        )
}

fn height() -> f32 {
    use_theme().scaled_control_px(HEIGHT).max(HEIGHT)
}

fn name(board: Board, path: &Path) -> impl View + use<> {
    let (frame, drag) = (board.frame, board.cards.drag);
    let section = Section::new(frame, path, move || board.all.room());
    let at = Memo::new({
        let path = Rc::clone(path);
        move || board.lane_of(&path)
    });
    // How much of this stage people see, from 0 to 1: it follows the finger.
    let share = Memo::new(move || {
        let (offset, width) = (board.scroller.scroll_offset().get(), f64::from(board.lane_width()));
        let away = at.get().filter(|_| width > 0.0).map_or(1.0, |at| (offset / width - at as f64).abs());
        (1.0 - away).max(0.0) as f32
    });
    let is_current = Memo::new(move || share.get() >= 0.5);
    let is_hidden = Memo::new(move || at.get().is_none());
    let is_over = Memo::new({
        let path = Rc::clone(path);
        move || drag.is_over(&path)
    });
    let line = Memo::new({
        let path = Rc::clone(path);
        move || board.stages.with(|all| all.iter().find(|lane| lane.path == path).map_or(0, |lane| lane.heading()))
    });
    let id = move || frame.id(format_args!("name-{}", line.get()));
    let place = drag.name(path, move || section.name());
    let path = Rc::clone(path);
    Node::new()
        .test_id(id)
        .aria(
            AriaProps::new()
                .role(AriaRole::Tab)
                .selected(move || Some(if is_current.get() { AriaTriState::True } else { AriaTriState::False }))
                .label(move || section.label()),
        )
        .with(place)
        .style(move || {
            let theme = use_theme();
            let base = if is_over.get() { parts::tinted(&theme) } else { theme.surface.base };
            let (hover, active) = (hover_bg(&theme, base), active_bg(&theme, base));
            TypedStyle::new()
                .position_relative()
                .flex_row()
                .align_items(FlexAlign::Center)
                .flex_shrink(0.0)
                .gap(6.0)
                .height_px(height())
                .padding_xy(ROOM, 0.0)
                .bg(base)
                .color(if is_current.get() { theme.text.primary } else { theme.text.secondary })
                .opacity(if is_hidden.get() && !is_over.get() { 0.6 } else { 1.0 })
                .cursor(CursorKind::Pointer)
                .font_size(theme.typography.body.size)
                .font_weight(550)
                .on_hover_with(|style| style.bg(hover))
                .on_active_with(|style| style.bg(active))
        })
        .on_press(move |cx| {
            cx.stop_propagation();
            board.shared.has_ring.set(false);
            match untrack(|| at.get()) {
                Some(at) => board.show(at),
                None => board.all.set_open(&path, true),
            }
        })
        .child(section.value())
        .child(section.count())
        .child(Node::new().style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .position_absolute()
                .inset_left_px(ROOM)
                .inset_right_px(ROOM)
                .inset_bottom_px(0.0)
                .height_px(2.0)
                .radius(theme.radius.full)
                .bg(theme.text.primary)
                .opacity(share.get())
                .pointer_events_none()
        }))
}
