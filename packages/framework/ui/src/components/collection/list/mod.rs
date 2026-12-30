//! A collection as a list: one record below the other, each with its title, the number that counts, and a few more
//! fields in a quiet second line.
//!
//! The lines are those of the [`UseTable`](nativeview_collection_view::prelude::UseTable) in a [`VirtualList`], which
//! only has those that are on the screen. The headings of groups stay at the top while their records scroll. Below the
//! records comes a line that adds one.

mod fields;
mod heading;
mod keys;
mod lines;
mod record;

use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{FlexAlign, InteractionEvent};
use nativeview_accessibility::SetSemantics;
use nativeview_collection_view::prelude::{CellAt, UseTable};
use nativeview_primitives::SwipeReveal;
use nativeview_query::{EntityId, EntityValue};
use nativeview_reactive::{LocalSignal, Memo, StoredValue, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaRole, Interaction, UserSelect};
use nativeview_view::{
    AriaProps, IntoAnyView, KeyedRemount, Modifier, ModifierList, Node, NodeRef, Show, TypedEventModifier,
    View, table_effect, use_node_ref,
};
use nativeview_virtual_list::{
    AriaConfig, ItemType, RecycledSlot, StickyHeaderPlacement, StickySpec, VirtualList, VirtualListController,
};

use self::fields::Fields;
use self::lines::{End, Heading, Item, Taken};
use super::edges::{self, Edges};
use super::footer::footer;
use super::{CollectionFrame, LIST_BELOW, parts};
use crate::components::control_chrome::use_is_rtl;
use crate::components::interactive::InteractionProps;
use crate::shortcuts::use_is_apple_platform;
use crate::theme::use_theme;

/// Room at both ends of a line.
const SIDE: f32 = 18.0;

/// The values on the way to a group.
type Path = Rc<[EntityValue]>;

/// Shows a collection as a list. A layout of an app can have it as a part.
pub fn layout(frame: CollectionFrame) -> impl View {
    let frame = frame.for_list();
    List::new(frame).view()
}

/// What the parts of a list share.
#[derive(Clone, Copy)]
struct List {
    frame: CollectionFrame,
    node: NodeRef,
    scroller: VirtualListController,
    fields: Memo<Fields>,
    end: Memo<End>,
    /// Counts up when the table shows other lines.
    others: Memo<u64>,
    /// What the scroller knows of them.
    taken: StoredValue<Taken>,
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
    /// Whether people held Shift when they put a finger or the mouse on a line.
    has_shift: StoredValue<bool>,
    /// The line that was pulled aside last.
    pulled: LocalSignal<Option<SwipeReveal>>,
    /// A record is aside. Until it is back, all others do nothing else than to bring it there.
    is_aside: Memo<bool>,
    edges: Memo<Edges>,
    is_rtl: Memo<bool>,
    width: LocalSignal<f32>,
    is_wide: Memo<bool>,
}

/// A line that is no record.
#[derive(Clone, PartialEq)]
enum Stop {
    Heading(Path),
    /// The one that adds a record.
    New,
}

impl List {
    fn new(frame: CollectionFrame) -> Self {
        let node = use_node_ref();
        let edges = edges::follow(frame, node);
        let end = Memo::new(move || End::now(frame, edges.get().room));
        let (stop, shown) = (LocalSignal::new(None), LocalSignal::new(0));
        let width = LocalSignal::new(0.0_f32);
        let others = lines::others(frame);
        let pulled = LocalSignal::new(None::<SwipeReveal>);
        let taken = Taken::now(frame, others, end);
        Self {
            frame,
            node,
            scroller: lines::scroller(&taken),
            fields: Memo::new(move || Fields::of(frame)),
            end,
            others,
            headings: LocalSignal::new(Heading::all(frame)),
            taken: StoredValue::new(taken),
            shown,
            stop,
            cursor: Memo::new(move || {
                shown.get();
                lines::cursor(frame, stop, end)
            }),
            has_ring: LocalSignal::new(false),
            has_shift: StoredValue::new(false),
            pulled,
            is_aside: Memo::new(move || pulled.get().is_some_and(|swipe| swipe.pulled() > 0.0)),
            edges,
            is_rtl: Memo::new(|| use_is_rtl(None)),
            width,
            is_wide: Memo::new(move || width.get() >= LIST_BELOW),
        }
    }

    fn view(self) -> impl View {
        let frame = self.frame;
        self.follow();
        let is_empty = Memo::new(move || frame.table.lines() == 0);
        Node::new()
            .node_ref(self.node)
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
                    .style(|| {
                        TypedStyle::new()
                            .position_relative()
                            .flex_grow(1.0)
                            .flex_basis_px(0.0)
                            .width_pct(100.0)
                            .min_height_px(0.0)
                            .overflow_clip()
                    })
                    .child(self.lines())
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

    fn lines(self) -> impl View {
        let headings = Memo::new(move || {
            self.headings.with(|headings| {
                let specs = headings.iter().map(|heading| StickySpec {
                    index: heading.line,
                    level: u16::try_from(heading.depth).unwrap_or(u16::MAX),
                });
                specs.collect::<Vec<_>>()
            })
        });
        // The box around a list with headings at its top has no size of its own.
        Node::new()
            .style(|| {
                TypedStyle::new()
                    .position_absolute()
                    .inset_top_px(0.0)
                    .inset_right_px(0.0)
                    .inset_bottom_px(0.0)
                    .inset_left_px(0.0)
            })
            .child(
                VirtualList::builder()
                    .controller(self.scroller)
                    .test_id(self.frame.id(format_args!("grid")))
                    .aria(AriaConfig::new().set_semantics(false))
                    .keyboard_navigation(false)
                    .get_key(move |line: usize| self.key(line))
                    .get_item_type(move |line: usize| ItemType(match self.item(line) {
                        Some(Item::Record(_)) => 0,
                        Some(Item::Heading(..)) => 1,
                        _ => 2,
                    }))
                    .sticky_headers(move || Some(headings.get().into()))
                    .render_sticky_header(move |pinned: StickyHeaderPlacement| {
                        match untrack(|| self.item(pinned.index)) {
                            Some(Item::Heading(_, path)) => heading::heading(self, path, None).into_any_view(),
                            _ => ().into_any_view(),
                        }
                    })
                    .render_recycled_item(move |slot: RecycledSlot| self.line(slot).into_any_view())
                    .with(self.stop_for_keys())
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
                self.scroller.visible_range().get().contains(&line).then(|| self.id(line))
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
                            untrack(|| self.go_to(0));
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
        let line = Memo::new(move || slot.index.get());
        let last = StoredValue::new(None);
        let item = Memo::new(move || {
            let now = if slot.active.get() { self.item(line.get()) } else { None };
            last.with_mut(|last| {
                if !self.is_renamed(last.as_ref(), now.as_ref()) {
                    *last = now;
                }
                last.clone()
            })
        });
        KeyedRemount::new(move || item.get(), move |item: &Option<Item>| match item {
            Some(Item::Record(record)) => record::record(self, record.clone(), line).into_any_view(),
            Some(Item::Heading(_, path)) => heading::heading(self, path.clone(), Some(line)).into_any_view(),
            Some(Item::End) => record::end(self).into_any_view(),
            None => ().into_any_view(),
        })
    }

    /// Whether a line has the record it had, under the id that the server gave it, while people type its name. It stays
    /// as it is until they are done: another field would lose their place, or the keyboard on the screen.
    fn is_renamed(self, before: Option<&Item>, now: Option<&Item>) -> bool {
        let (Some(Item::Record(before)), Some(Item::Record(now))) = (before, now) else {
            return false;
        };
        let table = self.frame.table;
        before != now
            && table.collection().known_as(before) == *now
            && table.editing().is_some_and(|editing| editing.record == *now)
    }

    /// What a line is called in tests, and for screen readers.
    fn id(self, line: usize) -> String {
        if self.end.get().line == Some(line) {
            return self.frame.id(format_args!("add"));
        }
        self.frame.id(format_args!("line-{line}"))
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
    fn set_open(self, path: &Path, open: bool) {
        self.frame.table.set_open(path, open);
        self.stop.set(Some(Stop::Heading(Rc::clone(path))));
        if let Some(line) = lines::line_of(self.frame, path) {
            self.reveal(line);
        }
    }

    /// Adds a record to a group, or to a list without groups, and lets people name it.
    fn add(self, path: &[EntityValue]) {
        self.name_new(|table| table.add_record(path));
    }

    /// Lets people name the record that `add` makes.
    fn name_new(self, add: impl FnOnce(UseTable) -> Option<EntityId>) {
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

/// Gives something small as much room as a finger needs. A press next to it does the same as one on it. For screen readers,
/// only the small one is there.
fn roomy(around: f32, press: impl Fn() + 'static, small: impl View + 'static) -> Node {
    Node::new()
        .aria(AriaProps::new().role(AriaRole::Presentation))
        .style(move || TypedStyle::new().flex_row().align_items(FlexAlign::Center).flex_shrink(0.0).hit_outset(around))
        .on_press(move |cx| {
            cx.stop_propagation();
            press();
        })
        .child(small)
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
