//! The names of the stages, where one stage is there at a time. The line below them follows the finger from name to name.
//!
//! With the keyboard they are what tabs are: one stop of the Tab key, and the arrows go from name to name. A stage that
//! people have hidden opens with Enter, so that nobody opens it on the way to another one.

use std::rc::Rc;

use nativeview_abi::{FlexAlign, InteractionEvent};
use nativeview_primitives::Orientation;
use nativeview_primitives::choice_group::choice_nav_index;
use nativeview_reactive::{LocalSignal, Memo, StoredValue, create_effect, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind, Interaction};
use nativeview_tables::StylePatchExt;
use nativeview_view::{AriaProps, IntoAnyView, KeyedRemount, ModifierList, Node, TypedEventModifier, View};
use nativeview_virtual_list::{
    AriaConfig, Axis, ItemKey, RecycledSlot, ScrollAlign, VirtualList, VirtualListController, VirtualListControllerConfig,
};

use super::{Board, Lane, SIDE, direction, filled, row};
use crate::components::collection::group::{Path, Section, key_of};
use crate::components::collection::{Phrase, parts};
use crate::components::interactive::{InteractionProps, active_bg, hover_bg};
use crate::theme::use_theme;

/// How high the names are, before the scale of the text.
const HEIGHT: f32 = 44.0;
/// Room beside each of them.
const ROOM: f32 = 10.0;
/// How wide most of them are.
const WIDTH: f32 = 96.0;

/// All names, and the one that the keys go from.
#[derive(Clone, Copy)]
struct Names {
    board: Board,
    /// Those that people have hidden come last.
    paths: Memo<Rc<[Path]>>,
    scroller: VirtualListController,
    at: LocalSignal<Option<Path>>,
    /// Whether people use the keyboard here, so that they have to see where they are.
    has_ring: LocalSignal<bool>,
}

impl Names {
    /// The place of the name that the keys go from.
    fn place(self) -> Option<usize> {
        self.at.with(|at| self.paths.with(|paths| paths.iter().position(|path| Some(path) == at.as_ref())))
    }

    /// Shows a stage, also one that people have hidden.
    fn open(self, path: &Path) {
        match self.board.lane_of(path) {
            Some(at) => self.board.show(at),
            None => self.board.all.set_open(path, true),
        }
    }

    /// Goes to the name at a place. Its stage comes along if it is not hidden.
    fn go_to(self, place: usize) {
        let Some(path) = self.paths.with(|paths| paths.get(place).cloned()) else {
            return;
        };
        self.scroller.scroll_to_index(place, ScrollAlign::Nearest);
        if let Some(at) = self.board.lane_of(&path) {
            self.board.show(at);
        }
        self.at.set(Some(path));
    }

    /// Does what a key means, and says whether it means something.
    fn press(self, key: &str) -> bool {
        if matches!(key, "Enter" | " " | "Space") {
            let at = self.at.get();
            at.iter().for_each(|path| self.open(path));
            return at.is_some();
        }
        let count = self.paths.with(|paths| paths.len());
        let is_rtl = self.board.shape.is_rtl;
        let to = choice_nav_index(count, self.place(), key, Orientation::Horizontal, is_rtl, true, |_| false);
        to.into_iter().for_each(|to| self.go_to(to));
        to.is_some()
    }

    /// Makes the node that scrolls the one stop of the Tab key.
    fn stop_for_keys(self) -> ModifierList {
        let frame = self.board.frame;
        let aria = AriaProps::new().role(AriaRole::TabList).label(move || frame.label()).active_descendant(move || {
            let place = self.place().filter(|at| self.scroller.visible_range().get().contains(at))?;
            let path = self.paths.with(|paths| paths.get(place).cloned())?;
            Some(id_of(self.board, &path))
        });
        ModifierList::new()
            .with(aria)
            .with(InteractionProps::new().focusable(true).tab_index(0_i16))
            .with(TypedEventModifier::<Interaction> {
                event: InteractionEvent::KeyDown,
                listener: Rc::new(move |cx| {
                    let ev = cx.event();
                    let is_plain = !(ev.meta() || ev.ctrl() || ev.alt() || ev.shift());
                    // A drag has the keys until it ends.
                    let is_free = is_plain && !untrack(|| self.board.cards.is_busy());
                    if is_free && untrack(|| self.press(ev.key())) {
                        self.has_ring.set(true);
                        cx.prevent_default();
                        cx.stop_propagation();
                    }
                }),
            })
            .with(TypedEventModifier::<Interaction> {
                event: InteractionEvent::Focus,
                listener: Rc::new(move |cx| self.has_ring.set(cx.event().flags().focus_visible())),
            })
            .with(TypedEventModifier::<Interaction> {
                event: InteractionEvent::Blur,
                listener: Rc::new(move |_| self.has_ring.set(false)),
            })
    }
}

/// What a name is called in tests, and for screen readers.
fn id_of(board: Board, path: &Path) -> String {
    let line = board.stages.with(|all| all.iter().find(|lane| lane.path == *path).map_or(0, |lane| lane.heading()));
    board.frame.id(format_args!("name-{line}"))
}

pub(super) fn names(board: Board) -> impl View {
    let (frame, drag, is_rtl) = (board.frame, board.cards.drag, board.shape.is_rtl);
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
    let names = Names { board, paths, scroller, at: LocalSignal::new(None), has_ring: LocalSignal::new(false) };
    // The name of the stage that people see stays in sight, also when they swipe, and the keys go on from it. But not
    // while they hold a card: the name that they are about to drop it on would move away.
    let current = Memo::new(move || {
        let at = board.first();
        paths.with(|paths| paths.get(at).cloned())
    });
    create_effect(move || {
        paths.with(|_| ());
        if !drag.coord.is_dragging() {
            untrack(|| scroller.scroll_to_index(board.first(), ScrollAlign::Center));
        }
        current.with(|_| ());
    });
    create_effect(move || names.at.set(current.get()));
    // A card that people hold over a name for a moment opens the stage, so that they can put it between others there.
    drag.shows(move |path| {
        if let Some(at) = board.lane_of(path) {
            board.show(at);
        }
    });
    let key = move |at: usize| untrack(|| paths.with(|paths| paths.get(at).map_or(ItemKey::from_u64(0), key_of)));
    Node::new()
        .style(|| {
            let theme = use_theme();
            TypedStyle::new()
                .position_relative()
                .width_pct(100.0)
                .flex_shrink(0.0)
                .min_height_px(height())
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
                            path.as_ref().map(|path| name(names, path))
                        })
                        .into_any_view()
                    })
                    .with(names.stop_for_keys().with(drag.row(scroller, is_rtl, true, true)))
                    // The ring is around the name that the keys go from.
                    .nv_style(|| {
                        // The line below the name shows where people are.
                        let style = TypedStyle::new().height_pct(100.0).scrollbar_none();
                        Some(style.on_focus_visible_with(|style| style.outline(0.0, use_theme().border.focus)))
                    })
                    .build(),
            ),
        )
}

fn height() -> f32 {
    use_theme().scaled_control_px(HEIGHT).max(HEIGHT)
}

fn name(names: Names, path: &Path) -> impl View + use<> {
    let board = names.board;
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
    let is_over = drag.over(path);
    let id = Memo::new({
        let path = Rc::clone(path);
        move || id_of(board, &path)
    });
    let has_ring = Memo::new({
        let path = Rc::clone(path);
        move || names.has_ring.get() && names.at.with(|at| *at == Some(Rc::clone(&path)))
    });
    let place = drag.name(path, move || section.name());
    let path = Rc::clone(path);
    Node::new()
        .debug_id(move || id.get())
        .test_id(move || id.get())
        .aria(
            AriaProps::new()
                .role(AriaRole::Tab)
                .selected(move || Some(if is_current.get() { AriaTriState::True } else { AriaTriState::False }))
                .label(move || {
                    let label = section.label();
                    if is_hidden.get() { format!("{label}, {}", frame.say(Phrase::Hidden)) } else { label }
                }),
        )
        .with(place)
        .style(move || {
            let theme = use_theme();
            let base = if is_over.get() { parts::tinted(&theme) } else { theme.surface.base };
            let (hover, active) = (hover_bg(&theme, base), active_bg(&theme, base));
            let style = TypedStyle::new()
                .position_relative()
                .flex_row()
                .align_items(FlexAlign::Center)
                .flex_shrink(0.0)
                .gap(6.0)
                .min_height_px(height())
                .padding_xy(ROOM, 0.0)
                .bg(base)
                .color(if is_current.get() { theme.text.primary } else { theme.text.secondary })
                .opacity(if is_hidden.get() && !is_over.get() { 0.6 } else { 1.0 })
                .cursor(CursorKind::Pointer)
                .font_size(theme.typography.body.size)
                .font_weight(550)
                .on_hover_with(|style| style.bg(hover))
                .on_active_with(|style| style.bg(active));
            let style = style.radius(theme.radius.md);
            if has_ring.get() { style.outline(2.0, theme.border.focus).outline_offset(-2.0) } else { style }
        })
        .on_press(move |cx| {
            cx.stop_propagation();
            board.shared.has_ring.set(false);
            names.has_ring.set(false);
            untrack(|| {
                names.at.set(Some(Rc::clone(&path)));
                names.open(&path);
            });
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
