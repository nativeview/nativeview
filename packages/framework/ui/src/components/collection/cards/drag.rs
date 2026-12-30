//! Cards in the hand: what people drag, where it would go, and what happens when they let go of it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use nativeview_abi::Key64;
use nativeview_collection_view::prelude::{CellAt, Line, Moved, Place, Shown, UseTable};
use nativeview_primitives::dnd::{
    ContainerDescriptor, DndAnnouncementKind, DndAxis, DndAnnouncements, DndContainerId, DndEvent, DndItemId, DragDropConfig,
    DragDropCoordinator, Draggable, DropPosition, DropZoneConfig, Droppable, ItemDescriptor, ScrollContainerState,
};
use nativeview_query::{EntityId, EntityValue};
use nativeview_reactive::{Callback, LocalSignal, Memo, StoredValue, create_effect, on_cleanup, untrack};
use nativeview_view::Modifier;
use nativeview_virtual_list::{ItemKey, VirtualListController};

use super::super::gallery::Columns;
use crate::components::collection::group::Path;
use crate::components::collection::{CollectionFrame, Phrase};

/// Shows the stage of a group.
type ShowStage = Rc<dyn Fn(&Path)>;

/// What the coordinator of a drag calls by numbers.
#[derive(Default)]
struct Known {
    /// The records of the mounted cards, and the lines that they are in.
    cards: HashMap<DndItemId, (EntityId, Memo<usize>)>,
    groups: HashMap<DndContainerId, (Path, usize)>,
    /// Shows the stage of a name that people hold a card over.
    show: Option<ShowStage>,
}

impl Known {
    fn group(&self, place: DndContainerId) -> Option<Path> {
        self.groups.get(&place).map(|(path, _)| Rc::clone(path))
    }
}

/// Cards in the hand.
#[derive(Clone, Copy)]
pub(in crate::components::collection) struct Drag {
    pub(in crate::components::collection) coord: DragDropCoordinator,
    table: UseTable,
    /// The cards are those of a gallery.
    columns: Option<Columns>,
    known: StoredValue<Known>,
    hand: LocalSignal<Option<Hand>>,
}

/// What people hold.
#[derive(Clone, PartialEq)]
pub(in crate::components::collection) struct Hand {
    /// The one that they took.
    pub(in crate::components::collection) front: Moved,
    /// All that go with it, in the order in which people see them.
    pub(in crate::components::collection) cards: Rc<[Moved]>,
    /// The line of the first. It stays mounted, also when it is scrolled away: it hears where the pointer is.
    key: Option<ItemKey>,
}

/// A card on the screen.
pub(in crate::components::collection) struct Card {
    line: usize,
    /// Its place among all records.
    at: usize,
    /// Whether others are below it.
    pub(in crate::components::collection) has_children: bool,
    moved: Moved,
}

/// The row of stages, and that of their names.
const ROWS: [DndContainerId; 2] = [DndContainerId::of("nv-board-row"), DndContainerId::of("nv-board-names")];

/// The place of all cards in a gallery. The headings of its groups are places of their own.
const GALLERY: DndContainerId = DndContainerId::of("nv-gallery");

/// The stage that a group is in, which is the outermost one.
pub(in crate::components::collection) fn stage_of(group: &[EntityValue]) -> Path {
    group.iter().take(1).cloned().collect()
}

fn id_of(record: &EntityId, group: &[EntityValue]) -> DndItemId {
    // A record with several tags has a card in each of their groups.
    DndItemId::of(&format!("{record:?} {group:?}"))
}

pub(in crate::components::collection) fn group_id(group: &Path) -> DndContainerId {
    DndContainerId::of(&format!("{group:?}"))
}

/// Where one stage is there at a time, its name is another place for the same cards.
fn name_id(group: &Path) -> DndContainerId {
    DndContainerId::of(&format!("name {group:?}"))
}

impl Drag {
    pub(in crate::components::collection) fn new(frame: CollectionFrame, columns: Option<Columns>) -> Self {
        let own = Rc::new(RefCell::new(None::<Self>));
        let hears = {
            let own = Rc::clone(&own);
            Callback::new(move |event: DndEvent| {
                let drag = *own.borrow();
                if let Some(drag) = drag {
                    untrack(|| drag.hear(event));
                }
            })
        };
        let drag = Self {
            coord: DragDropCoordinator::new(DragDropConfig::default(), Some(hears)),
            table: frame.table,
            columns,
            known: StoredValue::new(Known::default()),
            hand: LocalSignal::new(None),
        };
        drag.coord.set_announcements(Some(Box::new(Says(frame))));
        *own.borrow_mut() = Some(drag);
        drag
    }

    /// Makes a card something to drag, and a place to drop others in front of it or behind it.
    pub(in crate::components::collection) fn card<N: Fn() -> String + 'static>(
        self,
        record: &EntityId,
        group: &Path,
        line: Memo<usize>,
        name: N,
    ) -> impl Modifier + use<N> {
        let (id, lane) = (id_of(record, group), if self.columns.is_some() { GALLERY } else { group_id(&stage_of(group)) });
        self.known.with_mut(|known| known.cards.insert(id, (record.clone(), line)));
        on_cleanup(move || {
            let _is_there = self.known.try_write(|known| {
                if known.cards.get(&id).is_some_and(|(_, known)| *known == line) {
                    known.cards.remove(&id);
                }
            });
        });
        Draggable::new(move || ItemDescriptor {
            disabled: !self.can_move(),
            // Where the order follows from the values, a card has no place that people could choose.
            zone: if self.is_by_hand() { DropZoneConfig::SORTABLE } else { DropZoneConfig::CONTAINER_ONLY },
            ..ItemDescriptor::new(id, lane, line.get(), name())
        })
    }

    /// Makes a node the place of a group. `cards` scrolls the ones that it has, below a heading as high as this.
    pub(in crate::components::collection) fn place(
        self,
        group: &Path,
        cards: Option<(VirtualListController, fn() -> f32)>,
        name: impl Fn() -> String + 'static,
    ) -> Droppable {
        let id = group_id(group);
        self.knows(id, group);
        let group = Rc::clone(group);
        let place = Droppable::new(move || ContainerDescriptor {
            disabled: !self.takes(&group),
            // A hidden stage is only a name.
            is_label: cards.is_none(),
            parent_container: if self.columns.is_some() { Some(GALLERY) } else { cards.map(|_| ROWS[0]) },
            scroll: cards.map(|(_, heading)| ScrollContainerState {
                allow_y: true,
                nesting_depth: 1,
                header: heading(),
                ..ScrollContainerState::new(id)
            }),
            ..ContainerDescriptor::new(id, name())
        });
        match cards {
            Some((cards, _)) => place.scroll_to(move |_, y| cards.scroll_to_offset(f64::from(y))),
            None => place,
        }
    }

    /// Makes the scroller of a gallery the place of its cards. The `headings` of that height stay at its top.
    pub(in crate::components::collection) fn gallery(
        self,
        cards: VirtualListController,
        columns: Columns,
        headings: impl Fn() -> f32 + 'static,
    ) -> Droppable {
        create_effect(move || {
            let (offset, extent) = (cards.scroll_offset().get() as f32, cards.total_extent().get() as f32);
            untrack(|| self.coord.update_container_scroll(GALLERY, 0.0, offset, 0.0, extent));
        });
        let place = Droppable::new(move || ContainerDescriptor {
            axis: DndAxis::Grid,
            rtl: columns.is_rtl,
            scroll: Some(ScrollContainerState {
                allow_y: true,
                header: headings(),
                ..ScrollContainerState::new(GALLERY)
            }),
            ..ContainerDescriptor::new(GALLERY, "")
        });
        place.scroll_to(move |_, y| cards.scroll_to_offset(f64::from(y)))
    }

    /// Makes the name of a stage another place of its group. When people hold a card there for a moment, they see the
    /// stage.
    pub(in crate::components::collection) fn name(self, group: &Path, name: impl Fn() -> String + 'static) -> Droppable {
        let id = name_id(group);
        self.knows(id, group);
        let group = Rc::clone(group);
        Droppable::new(move || ContainerDescriptor {
            disabled: !self.takes(&group),
            parent_container: Some(ROWS[1]),
            collapsible: true,
            is_label: true,
            ..ContainerDescriptor::new(id, name())
        })
    }

    /// Remembers which group a place belongs to, for as long as the place is there. While a stage is hidden or comes
    /// back, there are two of them for a moment.
    fn knows(self, id: DndContainerId, group: &Path) {
        self.known.with_mut(|known| known.groups.entry(id).or_insert_with(|| (Rc::clone(group), 0)).1 += 1);
        on_cleanup(move || {
            let _is_there = self.known.try_write(|known| {
                let Some((_, places)) = known.groups.get_mut(&id) else { return };
                *places -= 1;
                if *places == 0 {
                    known.groups.remove(&id);
                }
            });
        });
    }

    /// What shows a stage while people hold a card over its name.
    pub(in crate::components::collection) fn shows(self, show: impl Fn(&Path) + 'static) {
        self.known.with_mut(|known| known.show = Some(Rc::new(show)));
    }

    /// Makes a row go on when people hold a card at one of its ends, if it `moves`: that of the names, or that of the
    /// stages. Nothing is dropped on the row itself.
    pub(in crate::components::collection) fn row(
        self,
        row: VirtualListController,
        is_rtl: bool,
        is_names: bool,
        moves: bool,
    ) -> Droppable {
        let id = ROWS[usize::from(is_names)];
        create_effect(move || {
            let (offset, extent) = (row.scroll_offset().get() as f32, row.total_extent().get() as f32);
            // Where text runs from right to left, the start is at 0 and everything else below that.
            let offset = if is_rtl { -offset } else { offset };
            untrack(|| self.coord.update_container_scroll(id, offset, 0.0, extent, 0.0));
        });
        let place = Droppable::new(move || ContainerDescriptor {
            disabled: true,
            rtl: is_rtl,
            scroll: Some(ScrollContainerState { allow_x: moves, rtl: is_rtl, ..ScrollContainerState::new(id) }),
            ..ContainerDescriptor::new(id, "")
        });
        place.scroll_to(move |x, _| row.scroll_to_offset(f64::from(x.abs())))
    }

    /// The hand, for as long as something is in it.
    pub(in crate::components::collection) fn hand(self) -> Option<Hand> {
        self.hand.get()
    }

    /// The stage that the card in the hand comes from.
    pub(in crate::components::collection) fn from(self) -> Option<Path> {
        self.hand.with(|hand| Some(stage_of(&hand.as_ref()?.front.from)))
    }

    /// On which side of a card the one in the hand would go. This runs again with every move, so the card is named only once.
    pub(in crate::components::collection) fn side(self, record: &EntityId, group: &Path) -> Memo<Option<DropPosition>> {
        let (id, group) = (id_of(record, group), Rc::clone(group));
        Memo::new(move || {
            let hit = self.coord.active_target().filter(|hit| hit.item == Some(id))?;
            (self.is_by_hand() && self.takes(&group)).then_some(hit.position)
        })
    }

    /// Whether people hold this card. A record with several tags has others, which stay where they are.
    pub(in crate::components::collection) fn holds(self, record: &EntityId, group: &Path) -> bool {
        let is_this = |moved: &Moved| moved.record == *record && moved.from[..] == group[..];
        self.hand.with(|hand| hand.iter().flat_map(|hand| hand.cards.iter()).any(is_this))
    }

    /// The line that stays mounted.
    pub(in crate::components::collection) fn kept(self) -> Option<ItemKey> {
        self.hand.with(|hand| hand.as_ref()?.key)
    }

    /// Whether a card would go into this group if people let go of it now. If the order is theirs, a mark in a gallery
    /// shows more than this.
    pub(in crate::components::collection) fn over(self, group: &Path) -> Memo<bool> {
        let (places, group) = ([group_id(group), name_id(group)], Rc::clone(group));
        Memo::new(move || {
            let is_beside = || {
                let card = self.coord.active_target().and_then(|hit| self.found(hit.item?));
                card.is_some_and(|card| card.moved.from[..] == group[..]) && self.takes(&group)
            };
            places.iter().any(|place| self.coord.is_container_over(*place))
                || (self.columns.is_some() && !self.is_by_hand() && is_beside())
        })
    }

    /// Whether the order of the cards is one that people set by hand.
    pub(in crate::components::collection) fn is_by_hand(self) -> bool {
        self.table.view().read(|view| view.is_ordered_by_hand()).unwrap_or(false)
    }

    /// Whether people can bring cards to another group, or in a gallery to another place.
    pub(in crate::components::collection) fn can_move(self) -> bool {
        let field = self.table.spec().with(|spec| spec.groups.first().map(|group| group.field.clone()));
        let has_groups = self.table.rules(|rules| field.is_some_and(|field| rules.of(&field).is_possible()));
        (has_groups || (self.columns.is_some() && self.is_by_hand())) && self.table.editing().is_none()
    }

    /// Whether a group takes the cards in the hand. An empty hand can go everywhere.
    fn takes(self, group: &Path) -> bool {
        self.hand.with(|hand| hand.as_ref().is_none_or(|hand| self.can_move_to(&hand.cards, group)))
    }

    /// Whether cards can go to a stage. The one where they are now is one, too.
    pub(in crate::components::collection) fn can_move_to(self, cards: &[Moved], group: &Path) -> bool {
        self.table.can_place(cards, Place { group, ..Place::default() })
    }

    /// Moves cards to the end of a stage, and says whether they are there. They stay in the inner groups that they are in.
    pub(in crate::components::collection) fn move_to(self, cards: &[Moved], group: &Path) -> bool {
        self.table.place(cards, Place { group, ..Place::default() })
    }

    fn hear(self, event: DndEvent) {
        match event {
            DndEvent::DragStart { item, .. } => {
                if let Some(card) = self.found(item) {
                    let key = self.table.read(|shown| ItemKey::from_hash(&shown.outline.key(shown.view, card.line)));
                    let front = card.moved.clone();
                    self.hand.set(Some(Hand { front, cards: self.with_selected(card).into(), key }));
                }
            }
            DndEvent::DragEnd { to_container, target_item, position, .. } => {
                if let Some(hand) = self.hand.get() {
                    self.drop(&hand, to_container, target_item, position);
                }
                self.hand.set(None);
            }
            DndEvent::DragCancel { .. } => self.hand.set(None),
            DndEvent::HoverExpand { target } => self.show(target),
            DndEvent::DragOver { .. } => {}
        }
    }

    fn show(self, target: Key64) {
        let id = DndContainerId(target);
        let (group, show) = self.known.with(|known| (known.group(id), known.show.clone()));
        if let Some((group, show)) = group.zip(show) {
            show(&group);
        }
    }

    /// The card, and with it all that are selected if it is one of them.
    pub(in crate::components::collection) fn all_with(self, card: &Card) -> Vec<Moved> {
        let selected = self.table.selected_records();
        if selected.contains(&card.moved) { selected } else { vec![card.moved.clone()] }
    }

    /// The same. If the card is not one of those that are selected, only it is from then on.
    fn with_selected(self, card: Card) -> Vec<Moved> {
        let all = self.all_with(&card);
        if !self.table.selected_records().contains(&card.moved) {
            self.table.select(CellAt { record: card.at, field: 0 });
        }
        all
    }

    /// What people mean when they do something with a card: it, and all that are selected with it.
    pub(in crate::components::collection) fn take(self, record: &EntityId, group: &Path) -> Vec<Moved> {
        self.card_of(record, group).map(|card| self.with_selected(card)).unwrap_or_default()
    }

    /// A card that is on the screen.
    pub(in crate::components::collection) fn card_of(self, record: &EntityId, group: &Path) -> Option<Card> {
        self.found(id_of(record, group))
    }

    fn found(self, item: DndItemId) -> Option<Card> {
        let (record, line) = self.known.with(|known| known.cards.get(&item).cloned())?;
        let line = line.get();
        let found = self.table.line(line, |shown, found| match found {
            // If the record has just gone, the next one has its line until the list knows.
            Line::Record { id, at, children, .. } if *id == record => {
                let moved = Moved { record: id.clone(), from: shown.outline.path(shown.view, line) };
                Some(Card { line, at, has_children: children > 0, moved })
            }
            _ => None,
        });
        found.flatten()
    }

    fn drop(self, hand: &Hand, place: DndContainerId, on: Option<DndItemId>, position: DropPosition) {
        let front = &hand.front;
        let on = on.and_then(|on| self.found(on));
        // The cards of a gallery are in one place, whatever their group is.
        let stage = match &on {
            Some(card) if self.columns.is_some() => Some(Path::from(&card.moved.from[..])),
            _ => self.known.with(|known| known.group(place)),
        };
        // Nothing has shown that they could go there, so nobody has to hear why they do not.
        let Some(stage) = stage.filter(|stage| self.can_move_to(&hand.cards, stage)) else {
            return;
        };
        let group = match on.filter(|_| self.is_by_hand()) {
            Some(card) => {
                let beside = self.table.read(|shown| Beside::find(shown, &card, position, &hand.cards));
                // Nobody can put a card below itself.
                let Some(Beside { below, before }) = beside.flatten() else {
                    return;
                };
                let place = Place { group: &card.moved.from, below: below.as_ref(), before: before.as_ref() };
                self.table.place(&hand.cards, place).then(|| card.moved.from.clone())
            }
            None => self.move_to(&hand.cards, &stage).then(|| {
                stage.iter().chain(front.from.iter().skip(stage.len())).cloned().collect()
            }),
        };
        if let Some(group) = group {
            // In another group, it is another card.
            self.coord.lands_as(id_of(&front.record, &group));
        }
    }
}

/// The place next to a card.
struct Beside {
    /// The record that the card is below.
    below: Option<EntityId>,
    /// The first one behind the place that stays where it is.
    before: Option<EntityId>,
}

impl Beside {
    /// The place in front of a card or behind it, and behind all that is below it, for others that are `moved` there.
    /// `None` if it is below one of those.
    fn find(shown: Shown<'_>, card: &Card, position: DropPosition, moved: &[Moved]) -> Option<Self> {
        let record = |line: usize| match shown.outline.line(shown.view, line)? {
            Line::Record { id, depth, .. } => Some((id, depth)),
            Line::Heading { .. } => None,
        };
        let is_moved = |id: &EntityId| moved.iter().any(|moved| moved.record == *id);
        let above = |line: &usize| shown.outline.above(shown.view, *line).filter(|above| record(*above).is_some());
        let mut around = std::iter::successors(above(&card.line), above).filter_map(|line| Some(record(line)?.0));
        let below = around.next();
        if below.into_iter().chain(around).any(is_moved) {
            return None;
        }
        let (_, depth) = record(card.line)?;
        let behind = (card.line + usize::from(position == DropPosition::After)..).map_while(record);
        let mut beside = behind.take_while(|(_, at)| *at >= depth).filter(|(_, at)| *at == depth).map(|(id, _)| id);
        Some(Self { below: below.cloned(), before: beside.find(|id| !is_moved(id)).cloned() })
    }
}

/// What screen readers hear of a drag.
struct Says(CollectionFrame);

impl DndAnnouncements for Says {
    fn format(&self, kind: DndAnnouncementKind<'_>, out: &mut String) {
        let phrase = match kind {
            DndAnnouncementKind::PickedUp { item, .. } => Phrase::PickedUp(item),
            DndAnnouncementKind::Moved { container, .. } | DndAnnouncementKind::MovedToEmpty { container, .. } => {
                Phrase::Over(container)
            }
            DndAnnouncementKind::Dropped { item, container, .. } => Phrase::MovedTo { record: item, group: container },
            DndAnnouncementKind::Cancelled { item, .. } => Phrase::PutBack(item),
        };
        out.push_str(&self.0.say(phrase));
    }
}
