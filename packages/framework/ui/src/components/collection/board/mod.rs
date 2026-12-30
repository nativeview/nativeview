//! A collection as a board: its groups next to each other, as the stages of a deal, and in each of them its records as
//! cards.
//!
//! Only the cards have a surface. A stage is a list that shows one group, so what a list can do, cards can do as well. A
//! stage that people hide is a group that is closed, as in the list: it waits at the end of the board, and takes cards
//! there, too.
//!
//! Where there is no room for more, one stage is there at a time. The names of all of them stand above it, and a card
//! that is held over a name goes there.

mod drag;
mod hand;
mod keys;
mod lane;
mod menu;
mod names;
mod tray;

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, InteractionEvent};
use nativeview_primitives::dnd::Root;
use nativeview_reactive::{LocalSignal, Memo, StoredValue, create_effect, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaRole, Interaction, ScrollSnapAxis, ScrollSnapStrictness, UserSelect};
use nativeview_view::{
    AriaProps, IntoAnyView, KeyedRemount, ModifierList, Node, NodeRef, Show, TypedEventModifier, View, use_node_ref,
};
use nativeview_virtual_list::{
    AnchorConfig, AriaConfig, Axis, InitialAnchor, InlineDirection, ItemKey, RecycledSlot, ScrollAlign, VirtualList, VirtualListController,
    VirtualListControllerConfig,
};

pub(super) use self::drag::Drag;
pub(super) use self::menu::Menus;
use super::edges::{self, Edges};
use super::footer::footer;
use super::group::{Path, key_of};
use super::list::{self, List, Part, Seen, Shared, Stop};
use super::{CollectionFrame, LIST_BELOW, parts};
use crate::components::control_chrome::use_is_rtl;
use crate::components::interactive::InteractionProps;
use crate::theme::use_theme;

/// How wide a stage is, before the scale of the text.
const LANE: f32 = 288.0;
/// Room between two stages.
const GAP: f32 = 8.0;
/// Room at both ends of the board.
const SIDE: f32 = 14.0;

/// Shows a collection as a board. A layout of an app can have it as a part. Without groups there is nothing to stand next
/// to each other, and it is a list.
pub fn layout(frame: CollectionFrame) -> impl View {
    let frame = frame.for_list();
    let width = LocalSignal::new(0.0_f32);
    let left = StoredValue::new(Left::default());
    let kind = Memo::new(move || {
        let has_groups = frame.table.spec().with(|spec| !spec.groups.is_empty());
        has_groups.then(|| Shape { is_rtl: use_is_rtl(None), is_narrow: (1.0..LIST_BELOW).contains(&width.get()) })
    });
    Node::new()
        .style(around)
        .on_resize(move |cx| {
            width.set_if_changed(cx.event().width());
        })
        .child(KeyedRemount::new(move || kind.get(), move |shape: &Option<Shape>| match shape {
            Some(shape) => Board::new(frame, *shape, width, left).view().into_any_view(),
            None => list::layout(frame).into_any_view(),
        }))
}

/// What makes another board of it.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Shape {
    is_rtl: bool,
    /// There is room for one stage only.
    is_narrow: bool,
}

/// Where people were in stages that are not on the screen any more.
#[derive(Default)]
struct Left {
    /// The first stage that they saw, before the board got another shape.
    first: Option<Path>,
    seen: HashMap<ItemKey, Seen>,
}

/// A stage: an outermost group.
#[derive(Clone, PartialEq)]
struct Lane {
    path: Path,
    /// Its lines in the table, without its heading.
    lines: Range<usize>,
    /// People have not hidden it.
    is_open: bool,
}

impl Lane {
    /// The line of its heading.
    const fn heading(&self) -> usize {
        self.lines.start - 1
    }
}

/// What makes the records of a list cards.
#[derive(Clone, Copy)]
pub(super) struct Cards {
    pub(super) drag: Drag,
    pub(super) menus: Menus,
    /// The surface that they lie on.
    pub(super) ground: Memo<ColorRgba>,
}

/// A place on the board: the column, and the line in it.
type Spot = (usize, usize);

/// What the parts of a board share.
#[derive(Clone, Copy)]
struct Board {
    frame: CollectionFrame,
    node: NodeRef,
    edges: Memo<Edges>,
    shape: Shape,
    width: LocalSignal<f32>,
    /// The stages from the first to the last, as the view has them.
    stages: Memo<Rc<[Lane]>>,
    /// Those that stand next to each other.
    lanes: Memo<Rc<[Lane]>>,
    /// Those that people have hidden.
    closed: Memo<Rc<[Lane]>>,
    /// The row of stages. What is hidden comes last.
    scroller: VirtualListController,
    shared: Shared,
    /// All lines of the table as a list that nobody sees. It knows what the keys mean that say nothing about places.
    all: List,
    cards: Cards,
    left: StoredValue<Left>,
    /// The place in a stage that people came to from the side, and the one that they came from.
    wish: StoredValue<Option<(Spot, usize)>>,
}

impl Board {
    fn new(frame: CollectionFrame, shape: Shape, width: LocalSignal<f32>, left: StoredValue<Left>) -> Self {
        let node = use_node_ref();
        let edges = edges::follow(frame, node);
        let stages = Memo::new(move || {
            let found = frame.table.read(|shown| {
                let lanes = shown.outline.lanes().map(|lines| {
                    let path: Path = shown.outline.path(shown.view, lines.start).into();
                    Lane { is_open: shown.outline.is_open(&path), path, lines: lines.start + 1..lines.end }
                });
                lanes.collect::<Rc<[_]>>()
            });
            found.unwrap_or_default()
        });
        let those = |is_open: bool| {
            let of = move |all: &Rc<[Lane]>| all.iter().filter(|lane| lane.is_open == is_open).cloned().collect::<Rc<[_]>>();
            Memo::new(move || stages.with(of))
        };
        let (lanes, closed) = (those(true), those(false));
        // A board of another shape begins with the stage that people saw first.
        let first = left.with_mut(|left| left.first.take());
        let first = untrack(|| lanes.with(|lanes| lanes.iter().position(|lane| Some(&lane.path) == first.as_ref())));
        let usual = row(shape.is_rtl, LANE);
        // The stages reach the edges of the board only where they scroll, and not with their cards.
        let inner = Memo::new(move || Edges { left: 0.0, right: 0.0, ..edges.get() });
        let shared = Shared::new(inner);
        let cards = Cards {
            drag: Drag::new(frame),
            menus: Menus::new(frame),
            ground: Memo::new(|| use_theme().surface.base),
        };
        Self {
            frame,
            node,
            edges,
            shape,
            width,
            stages,
            lanes,
            closed,
            scroller: VirtualListController::new(VirtualListControllerConfig {
                // The room beside a stage is a part of it.
                padding_start: if shape.is_narrow { 0.0 } else { SIDE - GAP / 2.0 },
                padding_end: if shape.is_narrow { 0.0 } else { SIDE - GAP / 2.0 },
                item_count: untrack(|| lanes.with(|lanes| lanes.len())),
                anchor: AnchorConfig {
                    initial_anchor: first.map_or(InitialAnchor::Start, |at| InitialAnchor::Index(at, ScrollAlign::Start)),
                    ..usual.anchor
                },
                ..usual
            }),
            shared,
            all: List::new(frame, Memo::new(move || Part::all(frame)), shared, Some(cards), Seen::default()),
            cards,
            left,
            wish: StoredValue::new(None),
        }
    }

    /// Whether the hidden stages stand at the end of the row. On a narrow screen they are among the names, unless there
    /// is nothing else to see.
    fn has_tray(self) -> bool {
        !self.closed.with(|closed| closed.is_empty()) && (!self.shape.is_narrow || self.lanes.with(|lanes| lanes.is_empty()))
    }

    /// All stages, also those that people have hidden.
    fn paths(self) -> Vec<Path> {
        self.stages.with(|stages| stages.iter().map(|lane| Rc::clone(&lane.path)).collect())
    }

    /// The place of a stage in the row, if it is there.
    fn lane_of(self, path: &Path) -> Option<usize> {
        self.lanes.with(|lanes| lanes.iter().position(|lane| lane.path == *path))
    }

    /// Whether people can add a record to a stage. If it has groups in it, these have buttons for that.
    fn can_add(self, lane: &Lane) -> bool {
        let part = Part::of(Rc::clone(&lane.path), lane.lines.clone());
        part.adds(self.frame)
    }

    /// Hides a stage. People go on with the one that has its place now.
    fn hide(self, path: &Path) {
        let Some(at) = self.lane_of(path) else {
            return;
        };
        self.all.set_open(path, false);
        if let Some(last) = self.lanes.with(|lanes| lanes.len()).checked_sub(1) {
            self.go_to(at.min(last), 0);
        }
    }

    fn view(self) -> impl View {
        let frame = self.frame;
        self.follow();
        let is_empty = Memo::new(move || self.stages.with(|stages| stages.is_empty()));
        let board = Node::new()
            .node_ref(self.node)
            .test_id(frame.id(format_args!("board")))
            .style(move || {
                let theme = use_theme();
                around().bg(theme.surface.base).color(theme.text.primary)
            })
            .child(self.shape.is_narrow.then(|| names::names(self)))
            .child(
                Node::new()
                    .style(|| around().position_relative().flex_basis_px(0.0).overflow_clip())
                    .child(self.lanes())
                    .child(Show::new(move || is_empty.get(), move || {
                        let add = move || self.all.name_new(|table| table.add_near(None));
                        parts::nothing(frame, || 0.0, add)
                    })),
            )
            .child(footer(frame))
            .child(
                Node::new()
                    .test_id(frame.id(format_args!("below")))
                    .style(move || TypedStyle::new().flex_shrink(0.0).min_height_px(self.edges.get().below)),
            )
            .child(hand::hand(self))
            .child(menu::panel(self));
        Root::builder().coordinator(self.cards.drag.coord).nv_style(around()).children(board.into_any_view()).build()
    }

    /// Follows the groups of the table, and brings the stage that people are in onto the screen.
    fn follow(self) {
        self.all.follow();
        let columns = Memo::new(move || {
            let paths = self.lanes.with(|lanes| lanes.iter().map(|lane| Rc::clone(&lane.path)).collect::<Vec<_>>());
            (paths, self.has_tray())
        });
        create_effect(move || {
            let count = columns.with(|(paths, has_tray)| paths.len() + usize::from(*has_tray));
            untrack(|| self.scroller.replace_items(count));
        });
        // The card in the hand hears where the pointer is, so its stage stays there when it is scrolled away.
        create_effect(move || self.scroller.keep(self.cards.drag.from().as_ref().map(key_of)));
        // Kept as people scroll: when the board goes away, its scroller is gone first. The width is not followed, because
        // with another one the offset means another stage.
        create_effect(move || {
            self.scroller.scroll_offset().get();
            let at = untrack(|| self.first());
            let first = self.lanes.with(|lanes| lanes.get(at).map(|lane| Rc::clone(&lane.path)));
            self.left.with_mut(|left| left.first = first);
        });
        // Not where it is: another stage in front of it does not take it off the screen.
        let current = Memo::new(move || {
            let (column, _) = self.place()?;
            Some(self.lanes.with(|lanes| lanes.get(column).map(|lane| Rc::clone(&lane.path))))
        });
        create_effect(move || {
            if current.get().is_some()
                && let Some((column, _)) = untrack(|| self.place())
            {
                untrack(|| self.show(column));
            }
        });
    }

    /// Scrolls just as far as it takes to see a column.
    fn show(self, column: usize) {
        self.scroller.scroll_to_index(column, if self.shape.is_narrow { ScrollAlign::Start } else { ScrollAlign::Nearest });
    }

    /// The first column that people see, or the one that they see most of if there is one at a time.
    fn first(self) -> usize {
        let (offset, width) = (self.scroller.scroll_offset().get(), f64::from(self.lane_width()));
        if width > 0.0 { (offset / width).round() as usize } else { 0 }
    }

    /// How wide a stage is.
    fn lane_width(self) -> f32 {
        if self.shape.is_narrow { self.width.get() } else { use_theme().scaled_control_px(LANE) }
    }

    /// The stages next to each other, and what is hidden as the last.
    fn lanes(self) -> impl View {
        let Shape { is_rtl, is_narrow } = self.shape;
        let width = Memo::new(move || self.lane_width());
        let row = self.cards.drag.row(self.scroller, is_rtl, false, !is_narrow);
        // On a narrow screen, the stages make room for the rounded corners themselves, so that they go below them.
        let covered = move || if is_narrow { (0.0, 0.0) } else { (self.edges.get().left, self.edges.get().right) };
        Node::new().style(move || filled().inset_left_px(covered().0).inset_right_px(covered().1)).child(
            VirtualList::builder()
                .controller(self.scroller)
                .axis(Axis::Horizontal)
                .direction(direction(is_rtl))
                .test_id(self.frame.id(format_args!("lanes")))
                .aria(AriaConfig::new().set_semantics(false))
                .keyboard_navigation(false)
                .fixed_item_size(move || Some(width.get()))
                .get_key(move |at: usize| untrack(|| self.key(at)))
                .render_recycled_item(move |slot: RecycledSlot| self.slot(slot).into_any_view())
                .with(self.stop_for_keys().with(row))
                .nv_style(move || {
                    let theme = use_theme();
                    // The ring is around the card or the heading that the keys go from. Without one it is around all.
                    let ring = if self.place().is_some() { 0.0 } else { 2.0 };
                    let style = TypedStyle::new()
                        .height_pct(100.0)
                        .user_select(UserSelect::None)
                        .on_focus_visible_with(|style| style.outline(ring, theme.border.focus).outline_offset(-2.0));
                    // One stage at a time.
                    Some(if is_narrow {
                        style.scroll_snap_axis(ScrollSnapAxis::X).scroll_snap_strictness(ScrollSnapStrictness::Mandatory)
                    } else {
                        style
                    })
                })
                .build(),
        )
    }

    /// Makes the node that scrolls the one stop of the Tab key in the board, as in a list.
    fn stop_for_keys(self) -> ModifierList {
        let frame = self.frame;
        let aria = AriaProps::new()
            .role(AriaRole::Tree)
            .label(move || frame.label())
            .multiselectable(true)
            .key_shortcuts(keys::SHORTCUTS)
            .active_descendant(move || {
                let (column, _) = self.place().filter(|_| frame.table.editing().is_none())?;
                let has_stage = self.scroller.visible_range().get().contains(&column);
                // The heading of a stage does not scroll with its cards.
                let is_heading = |stop: &Option<Stop>| matches!(stop, Some(Stop::Heading(path)) if path.len() == 1);
                let is_there = has_stage && (self.shared.stop.with(is_heading) || self.shared.is_there.get());
                is_there.then(|| self.id_of_stop()).flatten()
            });
        ModifierList::new()
            .with(aria)
            .with(InteractionProps::new().focusable(true).tab_index(0_i16))
            .with(frame.takes_focus())
            .with(keys::keys(self))
            .with(TypedEventModifier::<Interaction> {
                event: InteractionEvent::Focus,
                listener: Rc::new(move |cx| {
                    if cx.event().flags().focus_visible() {
                        self.shared.has_ring.set(true);
                        // Without a place, the keys would have nowhere to start.
                        if untrack(|| self.place()).is_none() {
                            untrack(|| self.go_to(self.first(), 0));
                        }
                    }
                }),
            })
            .with(TypedEventModifier::<Interaction> {
                event: InteractionEvent::Blur,
                listener: Rc::new(move |_| self.shared.has_ring.set(false)),
            })
    }

    /// What the card or the heading that the keys go from is called.
    fn id_of_stop(self) -> Option<String> {
        if let Some(Stop::New(Some(group))) = self.shared.stop.get() {
            let line = self.lanes.with(|lanes| lanes.iter().find(|lane| lane.path == group).map(Lane::heading))?;
            return Some(self.frame.id(format_args!("new-{line}")));
        }
        self.all.cursor().map(|line| self.all.id(line))
    }

    fn key(self, at: usize) -> ItemKey {
        self.lanes.with(|lanes| lanes.get(at).map_or(ItemKey::from_u64(0), |lane| key_of(&lane.path)))
    }

    /// A place in the row. The stage of the card in the hand stays there when it is scrolled away.
    fn slot(self, slot: RecycledSlot) -> impl View {
        let last = StoredValue::new(None::<Option<Path>>);
        let shown = Memo::new(move || {
            let is_active = slot.active.get();
            let is_held = !is_active && self.cards.drag.from().as_ref().map(key_of) == Some(slot.key.get());
            if !is_held {
                last.set(is_active.then(|| {
                    let at = slot.index.get();
                    self.lanes.with(|lanes| lanes.get(at).map(|lane| Rc::clone(&lane.path)))
                }));
            }
            last.get()
        });
        KeyedRemount::new(move || shown.get(), move |shown: &Option<Option<Path>>| match shown {
            Some(Some(path)) => lane::lane(self, path).into_any_view(),
            Some(None) => tray::tray(self).into_any_view(),
            None => ().into_any_view(),
        })
    }
}

/// A row that scrolls to the side.
fn row(is_rtl: bool, width: f32) -> VirtualListControllerConfig {
    VirtualListControllerConfig {
        item_size_estimate: width,
        axis: Axis::Horizontal,
        direction: direction(is_rtl),
        ..VirtualListControllerConfig::default()
    }
}

const fn direction(is_rtl: bool) -> InlineDirection {
    if is_rtl { InlineDirection::Rtl } else { InlineDirection::Ltr }
}

/// Takes all the room there is.
fn around() -> TypedStyle {
    TypedStyle::new().flex_col().flex_grow(1.0).width_pct(100.0).min_width_px(0.0).min_height_px(0.0)
}

/// Covers what it is in.
fn filled() -> TypedStyle {
    TypedStyle::new().position_absolute().inset_top_px(0.0).inset_right_px(0.0).inset_bottom_px(0.0).inset_left_px(0.0)
}
