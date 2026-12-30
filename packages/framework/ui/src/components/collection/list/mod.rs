//! A collection as a list: one record below the other, each with its title, the number that counts, and a few more
//! fields in a quiet second line.
//!
//! The lines are those of the [`UseTable`](nativeview_collection_view::prelude::UseTable) in a [`VirtualList`], which
//! only has those that are on the screen. The headings of groups stay at the top while their records scroll. Below the
//! records comes a line that adds one.

mod card;
mod fields;
mod heading;
mod keys;
mod lines;
mod record;

use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{FlexAlign, InteractionEvent};
use nativeview_accessibility::SetSemantics;
use nativeview_collection_view::prelude::{CellAt, Line, UseTable};
use nativeview_primitives::{ScrollIntoViewOptions, SwipeReveal, use_scroll_into_view};
use nativeview_query::{EntityId, EntityValue};
use nativeview_reactive::{LocalSignal, Memo, StoredValue, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaRole, Interaction, UserSelect};
use nativeview_view::{
    AnyView, AriaProps, IntoAnyView, KeyedRemount, Modifier, ModifierList, Node, NodeRef, Show, TypedEventModifier,
    View, table_effect, use_node_ref,
};
use nativeview_virtual_list::{
    AriaConfig, ItemType, Px16, RecycledSlot, StickyHeaderPlacement, StickySpec, VirtualList, VirtualListController,
};

use self::fields::Fields;
pub(super) use self::card::{SIDE as CARD_SIDE, content as card_content};
pub(super) use self::keys::adds;
pub(super) use self::lines::{Part, Seen};
use self::lines::{End, Heading, Item, PINNED, Taken};
use super::cards::{Cards, menu::What};
use super::edges::{self, Edges};
use super::footer::footer;
use super::group::Path;
use super::width::{LIST_BELOW, Width};
use super::{CollectionFrame, parts, picture};
use crate::components::control_chrome::use_is_rtl;
use crate::components::interactive::InteractionProps;
use crate::shortcuts::use_is_apple_platform;
use crate::theme::use_theme;

/// Room at both ends of a line.
const SIDE: f32 = 18.0;
/// How high a list in a page is that has no records, before the scale of the text.
const NOTHING: f32 = 120.0;

/// Shows a collection as a list. A layout of an app can have it as a part.
pub fn layout(frame: CollectionFrame) -> impl View {
    let frame = frame.for_list();
    let node = use_node_ref();
    let shared = Shared::new(edges::follow(frame, node));
    List::new(frame, Memo::new(move || Part::all(frame)), shared, None, Seen::default()).view(node)
}

/// What the lists next to each other in a board share: people are in one of them.
#[derive(Clone, Copy)]
pub(super) struct Shared {
    /// Where the keys go from, if that is no record.
    pub(super) stop: LocalSignal<Option<Stop>>,
    /// Whether people use the keyboard, so that they have to see where they are.
    pub(super) has_ring: LocalSignal<bool>,
    /// The line that was pulled aside last.
    pulled: LocalSignal<Option<SwipeReveal>>,
    /// A record is aside. Until it is back, all others do nothing else than to bring it there.
    is_aside: Memo<bool>,
    /// Whether the line that the keys go from is on the screen, in the stage that it is in.
    pub(super) is_there: LocalSignal<bool>,
    /// What the system covers.
    pub(super) edges: Memo<Edges>,
}

impl Shared {
    pub(super) fn new(edges: Memo<Edges>) -> Self {
        let pulled = LocalSignal::new(None::<SwipeReveal>);
        Self {
            edges,
            stop: LocalSignal::new(None),
            has_ring: LocalSignal::new(false),
            is_there: LocalSignal::new(false),
            pulled,
            is_aside: Memo::new(move || pulled.get().is_some_and(|swipe| swipe.pulled() > 0.0)),
        }
    }
}

/// What the parts of a list share.
#[derive(Clone, Copy)]
pub(super) struct List {
    frame: CollectionFrame,
    /// The records are cards on a board.
    cards: Option<Cards>,
    scroller: VirtualListController,
    fields: Memo<Fields>,
    /// The lines that it shows.
    part: Memo<Part>,
    end: Memo<End>,
    /// Counts up when the table shows other lines.
    others: Memo<u64>,
    /// What the scroller knows of them.
    taken: StoredValue<Taken>,
    /// Where people were in this list when it was on the screen before.
    seen: Seen,
    /// The card in a gallery that people came to from above or below, and how far from the side the first one of them was.
    column: StoredValue<Option<(usize, Px16)>>,
    /// Counts up when the scroller has the lines that the table shows. What is in the lines follows this and not the
    /// table: else a line would show the next record for a moment, before it moves on.
    shown: LocalSignal<u64>,
    headings: LocalSignal<Arc<[Heading]>>,
    /// Where the keys go from, if that is no record.
    stop: LocalSignal<Option<Stop>>,
    /// The line that the keys go from.
    cursor: Memo<Option<usize>>,
    /// Whether people use the keyboard, so that they have to see where they are.
    has_ring: LocalSignal<bool>,
    is_there: LocalSignal<bool>,
    /// Whether people held Shift when they put a finger or the mouse on a line.
    has_shift: StoredValue<bool>,
    /// The line that was pulled aside last.
    pulled: LocalSignal<Option<SwipeReveal>>,
    /// A record is aside. Until it is back, all others do nothing else than to bring it there.
    is_aside: Memo<bool>,
    edges: Memo<Edges>,
    is_rtl: Memo<bool>,
    width: Width,
    is_wide: Memo<bool>,
}

/// A line that is no record.
#[derive(Clone, PartialEq)]
pub(super) enum Stop {
    Heading(Path),
    /// The one that adds a record to this group, or to a list without groups.
    New(Option<Path>),
}

impl List {
    /// What a record is called.
    fn name(self, record: &EntityId) -> Memo<String> {
        let record = record.clone();
        Memo::new(move || self.fields.with(|fields| fields.name(self.frame, &record)))
    }

    pub(super) fn new(
        frame: CollectionFrame,
        part: Memo<Part>,
        shared: Shared,
        cards: Option<Cards>,
        seen: Seen,
    ) -> Self {
        let Shared { stop, has_ring, is_there, pulled, is_aside, edges } = shared;
        let end = Memo::new(move || part.with(|part| End::now(frame, part, edges.get().room)));
        let shown = LocalSignal::new(0);
        let width = Width::new();
        let others = lines::others(frame);
        let taken = Taken::now(frame, others, part, end);
        let fields = Memo::new(move || Fields::of(frame));
        let columns = cards.and_then(|cards| cards.columns);
        let height = match columns {
            Some(columns) if untrack(|| fields.with(|fields| fields.cover.is_some())) => {
                card::HEIGHT + columns.width / picture::COVER
            }
            _ if cards.is_some() => card::HEIGHT,
            _ => lines::HEIGHT,
        };
        Self {
            frame,
            cards,
            seen,
            scroller: lines::scroller(&taken, height, columns, seen),
            fields,
            part,
            end,
            others,
            headings: LocalSignal::new(untrack(|| part.with(|part| Heading::all(frame, part)))),
            taken: StoredValue::new(taken),
            shown,
            column: StoredValue::new(None),
            stop,
            cursor: Memo::new(move || {
                shown.get();
                lines::cursor(frame, stop, part, end)
            }),
            has_ring,
            is_there,
            has_shift: StoredValue::new(false),
            pulled,
            is_aside,
            edges,
            is_rtl: Memo::new(|| use_is_rtl(None)),
            width,
            is_wide: Memo::new(move || !width.is_below(LIST_BELOW)),
        }
    }

    pub(super) fn view(self, node: NodeRef) -> Node {
        let frame = self.frame;
        self.follow();
        let is_empty = Memo::new(move || frame.table.lines() == 0);
        let height = self.height_in_page(is_empty);
        Node::new()
            .node_ref(node)
            .test_id(frame.id(format_args!("list")))
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .flex_col()
                    .flex_grow(1.0)
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .min_height_px(0.0)
                    .bg(theme.surface.base)
                    .color(theme.text.primary)
            })
            .on_resize(move |cx| self.width.set(cx.event().width()))
            .child(
                Node::new()
                    .style(move || {
                        let style = TypedStyle::new().position_relative().width_pct(100.0).min_height_px(0.0).overflow_clip();
                        match height.get() {
                            Some(height) => style.flex_shrink(0.0).height_px(height),
                            None => style.flex_grow(1.0).flex_basis_px(0.0),
                        }
                    })
                    .child(self.lines())
                    .child(Show::new(move || height.get().is_some(), move || self.place_in_page()))
                    .child(Show::new(move || is_empty.get(), move || {
                        let add = move || self.name_new(|table| table.add_near(None));
                        parts::nothing(frame, || 0.0, add)
                    })),
            )
            .child(footer(frame))
            .child(
                Node::new()
                    .test_id(frame.id(format_args!("below")))
                    .style(move || TypedStyle::new().flex_shrink(0.0).min_height_px(self.edges.get().below)),
            )
    }

    /// How high the list is if it does not scroll by itself: as high as its lines, or as what it says without any.
    fn height_in_page(self, is_empty: Memo<bool>) -> Memo<Option<f32>> {
        let frame = self.frame;
        Memo::new(move || {
            let lines = || self.scroller.total_extent().get() as f32;
            let nothing = || use_theme().scaled_control_px(NOTHING).max(NOTHING);
            frame.look.get().is_in_page.then(|| if is_empty.get() { nothing() } else { lines() })
        })
    }

    /// Where the line is that the keys go from. The page around the list scrolls there.
    fn place_in_page(self) -> impl View {
        let place = Memo::new(move || {
            let line = self.cursor.get().filter(|_| self.has_ring.get())?;
            self.scroller.total_extent().get();
            let frame = self.scroller.item_frame(self.place_of(line))?;
            Some((frame.main_offset_px16.to_f32(), frame.main_size_px16.to_f32()))
        });
        // Each place is something new: what only moves would be looked for where it was before.
        KeyedRemount::new(move || place.get(), |place: &Option<(f32, f32)>| {
            place.map(|(top, height)| {
                let node = use_node_ref();
                use_scroll_into_view(node, || true, ScrollIntoViewOptions::nearest());
                Node::new().node_ref(node).style(TypedStyle::new()
                    .position_absolute()
                    .inset_left_px(0.0)
                    .inset_top_px(top)
                    .width_px(1.0)
                    .height_px(height)
                    .pointer_events_none())
            })
        })
    }

    /// The cards of a stage. What is around them has the keys.
    pub(super) fn stage(self, cards: Cards) -> impl View {
        self.follow();
        self.follow_cards(cards);
        self.lines()
    }

    /// The line of the table that the keys go from.
    pub(super) fn cursor(self) -> Option<usize> {
        self.cursor.get()
    }

    /// Whether the last line adds a record.
    pub(super) fn has_end(self) -> bool {
        self.end.get().line.is_some()
    }

    pub(super) const fn scroller(self) -> VirtualListController {
        self.scroller
    }

    pub(super) const fn frame(self) -> CollectionFrame {
        self.frame
    }

    /// Whether cards stand next to each other in it.
    fn has_columns(self) -> bool {
        self.cards.is_some_and(|cards| cards.columns.is_some())
    }

    /// Whether it is all that people see of the collection, and not one stage of a board.
    fn is_whole(self) -> bool {
        self.cards.is_none() || self.has_columns()
    }

    /// The room at the left and at the right of what goes from one side of the list to the other. In a gallery the scroller
    /// has it, but not for a heading that `is_pinned`.
    fn sides(self, is_pinned: bool) -> (f32, f32) {
        if self.has_columns() {
            let side = if is_pinned { SIDE } else { 0.0 };
            return (side, side);
        }
        let edges = self.edges.get();
        (SIDE + edges.left, SIDE + edges.right)
    }

    /// Opens the menu of the card that the keys go from, and says whether there is one.
    pub(super) fn open_menu_here(self) -> bool {
        let Some(cards) = self.cards.filter(|_| self.stop.with(Option::is_none)) else {
            return false;
        };
        let card = self.cursor.get().and_then(|line| {
            self.frame.table.line(line, |shown, found| match found {
                Line::Record { id, .. } => Some(What::Card(id.clone(), shown.outline.path(shown.view, line).into())),
                Line::Heading { .. } => None,
            })
        });
        let Some(card) = card.flatten() else {
            return false;
        };
        cards.menus.open(card);
        true
    }

    fn lines(self) -> impl View {
        let headings = Memo::new(move || {
            self.headings.with(|headings| {
                let specs = headings.iter().map(|heading| StickySpec {
                    index: self.place_of(heading.line),
                    level: u16::try_from(heading.depth).unwrap_or(u16::MAX),
                });
                specs.collect::<Vec<_>>()
            })
        });
        // The box around a list with headings at its top has no size of its own.
        Node::new()
            .with(self.cards.and_then(|cards| {
                let headings = move || {
                    let levels = self.frame.table.spec().with(|spec| spec.groups.len()).min(usize::from(PINNED));
                    levels as f32 * heading::height()
                };
                Some(cards.drag.gallery(self.scroller, cards.columns?, headings))
            }))
            .style(move || {
                // Lines and headings go below what the system covers at the sides. Cards have to be beside it.
                let edges = if self.has_columns() { self.edges.get() } else { Edges::default() };
                TypedStyle::new()
                    .position_absolute()
                    .inset_top_px(0.0)
                    .inset_right_px(edges.right)
                    .inset_bottom_px(0.0)
                    .inset_left_px(edges.left)
            })
            .child(
                VirtualList::builder()
                    .controller(self.scroller)
                    .test_id(move || Some(self.id_of("grid", "grid")))
                    .aria(AriaConfig::new().set_semantics(false))
                    .keyboard_navigation(false)
                    .get_key(move |place: usize| self.key(self.line_at(place)))
                    .get_item_type(move |place: usize| ItemType(match self.item(self.line_at(place)) {
                        Some(Item::Record(..)) => 0,
                        Some(Item::Heading(..)) => 1,
                        _ => 2,
                    }))
                    .get_col_span(move |(place, columns): (usize, usize)| self.span(place, columns))
                    .sticky_headers(move || Some(headings.get().into()))
                    .render_sticky_header(move |pinned: StickyHeaderPlacement| {
                        match untrack(|| self.item(self.line_at(pinned.index))) {
                            Some(Item::Heading(_, path)) => self.inside(heading::heading(self, path, None)),
                            _ => ().into_any_view(),
                        }
                    })
                    .render_recycled_item(move |slot: RecycledSlot| self.line(slot).into_any_view())
                    .with(if self.is_whole() { self.stop_for_keys() } else { ModifierList::new() })
                    .nv_style(move || {
                        let theme = use_theme();
                        // The ring is around the line that the keys go from. Without one it is around the list.
                        let ring = if self.cursor.get().is_some() { 0.0 } else { 2.0 };
                        Some(
                            TypedStyle::new()
                                .user_select(UserSelect::None)
                                .on_focus_visible_with(|style| style.outline(ring, theme.border.focus).outline_offset(-2.0)),
                        )
                    })
                    .build(),
            )
    }

    /// Makes the node that scrolls the one stop of the Tab key in the list. Screen readers hear of the line that the
    /// keys go from.
    ///
    /// A list with parts that open is a tree for them. It is one without groups too: only in a tree can the lines have
    /// boxes and buttons.
    fn stop_for_keys(self) -> ModifierList {
        let frame = self.frame;
        let aria = AriaProps::new()
            .role(AriaRole::Tree)
            .label(move || frame.label())
            .multiselectable(true)
            .key_shortcuts(move || Some(if use_is_apple_platform() { "Meta+Enter Space Delete" } else { "Control+Enter Space Delete" }))
            .active_descendant(move || {
                let line = self.cursor.get().filter(|_| frame.table.editing().is_none())?;
                self.scroller.visible_range().get().contains(&self.place_of(line)).then(|| self.id(line))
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
                        self.has_ring.set(true);
                        // Without a line, the keys would have nowhere to start.
                        if untrack(|| self.cursor.get()).is_none() {
                            untrack(|| self.go_to(self.line_at(0)));
                        }
                    }
                }),
            })
            .with(TypedEventModifier::<Interaction> {
                event: InteractionEvent::Blur,
                listener: Rc::new(move |_| self.has_ring.set(false)),
            })
    }

    /// A place in the scroller. Its content is made again when another record comes to it.
    fn line(self, slot: RecycledSlot) -> impl View {
        let line = Memo::new(move || {
            self.shown.get();
            self.line_at(slot.index.get())
        });
        let last = StoredValue::new(None);
        let item = Memo::new(move || {
            let is_active = slot.active.get();
            let now = if is_active { self.item(line.get()) } else { None };
            // The card in the hand is there also when it is scrolled away: it hears where the pointer is.
            let is_held = !is_active && self.cards.is_some_and(|cards| cards.drag.kept() == Some(slot.key.get()));
            last.with_mut(|last| {
                let is_renamed = match (last.as_ref(), &now) {
                    (Some(Item::Record(before, _)), Some(Item::Record(now, _))) => self.frame.is_renamed(before, now),
                    _ => false,
                };
                if !is_held && !is_renamed {
                    *last = now;
                }
                last.clone()
            })
        });
        KeyedRemount::new(move || item.get(), move |item: &Option<Item>| match item {
            Some(Item::Record(record, group)) => match self.cards {
                Some(cards) => {
                    let group = group.clone().or_else(|| self.group()).unwrap_or_default();
                    self.inside(card::card(self, cards, record.clone(), &group, line, slot.main_size))
                }
                None => record::record(self, record.clone(), line).into_any_view(),
            },
            Some(Item::Heading(_, path)) => self.inside(heading::heading(self, path.clone(), Some(line))),
            Some(Item::End) => self.inside(record::end(self)),
            None => ().into_any_view(),
        })
    }

    /// Leaves room beside a line in a stage of a board, see [`Cards::gutter`].
    fn inside(self, line: impl View + 'static) -> AnyView {
        match self.cards.filter(|cards| cards.columns.is_none()) {
            Some(Cards { gutter, .. }) => {
                let style = move || beside(gutter, TypedStyle::new().flex_col().width_pct(100.0));
                Node::new().style(style).child(line).into_any_view()
            }
            None => line.into_any_view(),
        }
    }

    /// What a line is called in tests, and for screen readers.
    pub(super) fn id(self, line: usize) -> String {
        if self.end.get().line == Some(line) {
            return self.end_id();
        }
        self.frame.id(format_args!("line-{line}"))
    }

    /// What the line that adds a record is called there.
    fn end_id(self) -> String {
        self.id_of("add", "new")
    }

    /// What a part of the list is called there. If the list shows one group, it has the number of its heading.
    fn id_of(self, whole: &str, of_group: &str) -> String {
        match self.group().and_then(|group| lines::line_of(self.frame, &group)) {
            Some(line) => self.frame.id(format_args!("{of_group}-{line}")),
            None => self.frame.id(format_args!("{whole}")),
        }
    }

    /// The group that all lines are in, if the list shows one.
    fn group(self) -> Option<Path> {
        self.part.with(|part| part.group.clone())
    }

    /// Selects the record that people tap, and opens it.
    fn press(self, record: &EntityId, at: usize, extend: bool) {
        let table = self.frame.table;
        self.has_ring.set(false);
        let cell = CellAt { record: at, field: untrack(|| self.fields.with(|fields| fields.title_at)) };
        if extend {
            return table.extend(cell);
        }
        table.select(cell);
        self.frame.open(record);
    }

    /// Opens or closes a group. The keys go on from its heading, which stays on the screen.
    pub(super) fn set_open(self, path: &Path, open: bool) {
        self.frame.table.set_open(path, open);
        self.stop.set(Some(Stop::Heading(Rc::clone(path))));
        if let Some(line) = lines::line_of(self.frame, path) {
            self.reveal(line);
        }
    }

    /// Adds a record to a group, or to a list without groups, and lets people name it.
    pub(super) fn add(self, path: &[EntityValue]) {
        self.name_new(|table| table.add_record(path));
    }

    /// Lets people name the record that `add` makes.
    pub(super) fn name_new(self, add: impl FnOnce(UseTable) -> Option<EntityId>) {
        let table = self.frame.table;
        self.put_back();
        let Some(record) = add(table) else {
            return;
        };
        // The table starts with the first field. That can be a box, which has its place in front of the title.
        let title_at = untrack(|| self.fields.with(|fields| fields.title_at));
        let at = untrack(|| {
            table.selection(|selection| {
                let is_there = selection.current().is_some_and(|(current, _)| *current == record);
                selection.cursor().filter(|_| is_there)
            })
        });
        if let Some(CellAt { record, .. }) = at.filter(|at| at.field != title_at) {
            table.select(CellAt { record, field: title_at });
            table.edit(None);
        }
    }

    /// Closes the record that is pulled aside, and says whether there is one. A press anywhere else does only this.
    fn put_back(self) -> bool {
        let pulled = self.pulled.peek();
        let is_open = pulled.is_some_and(SwipeReveal::is_open);
        if let Some(swipe) = pulled {
            swipe.set_open(false);
        }
        is_open
    }
}

/// Leaves room at both sides.
pub(super) fn beside(gutter: Memo<(f32, f32)>, style: TypedStyle) -> TypedStyle {
    let (left, right) = gutter.get();
    style.padding_left(left).padding_right(right)
}

/// Gives something small as much room as a finger needs. A press next to it does the same as one on it, and goes on to what
/// is around it if `press` says that it did nothing. For screen readers, only the small one is there.
fn roomy(around: f32, press: impl Fn() -> bool + 'static, small: impl View + 'static) -> Node {
    Node::new()
        .aria(AriaProps::new().role(AriaRole::Presentation))
        .style(move || TypedStyle::new().flex_row().align_items(FlexAlign::Center).flex_shrink(0.0).hit_outset(around))
        .on_press(move |cx| {
            if press() {
                cx.stop_propagation();
            }
        })
        .child(small)
}

/// For what is done with every press.
fn done(press: impl Fn()) -> impl Fn() -> bool {
    move || {
        press();
        true
    }
}

/// Says where a line is among those of its group, for screen readers.
fn counted(list: List, line: Memo<usize>) -> impl Modifier {
    table_effect(
        move || list.place(line.get()),
        |tx, node, (at, of): &(u32, u32)| {
            tx.edit::<SetSemantics>(node).pos_in_set(*at).set_size(*of);
        },
    )
}
