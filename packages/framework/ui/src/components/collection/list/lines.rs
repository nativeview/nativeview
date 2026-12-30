//! The lines of the table in the scroller: which there are, and which of them people see.

use std::ops::Range;
use std::sync::Arc;

use nativeview_collection_view::prelude::{Formula, Group, Line, Shown, Sort};
use nativeview_query::EntityId;
use nativeview_reactive::{LocalSignal, Memo, StoredValue, batch, create_effect, untrack};
use nativeview_virtual_list::{
    AnchorConfig, AnchorSnapshot, GridColumns, GridLayoutConfig, InitialAnchor, InlineDirection, ItemKey, Px16, RevealPhase,
    ScrollAlign, StickyMode, VirtualListController, VirtualListControllerConfig,
};

use super::{List, SIDE, Stop, card};
use crate::components::collection::cards::Cards;
use crate::components::collection::CollectionFrame;
use crate::components::collection::gallery::Columns;
use crate::components::collection::group::{Path, Room};

/// How high most lines are, before the scale of the text.
pub(super) const HEIGHT: f32 = 62.0;
/// Headings of more groups in groups than this do not stay at the top, or they would leave no room on a phone.
pub(super) const PINNED: u16 = 2;

/// The lines of the table that a list shows: all of them, or those below the heading of a group.
///
/// Everything in a list counts the lines of the table. Only the scroller counts from the first line of the part.
#[derive(Clone, PartialEq, Default)]
pub(in crate::components::collection) struct Part {
    from: usize,
    len: usize,
    /// The group. Its heading stands elsewhere.
    pub(super) group: Option<Path>,
}

impl Part {
    /// Those of a group.
    pub(in crate::components::collection) fn of(group: Path, lines: Range<usize>) -> Self {
        Self { from: lines.start, len: lines.len(), group: Some(group) }
    }

    /// All of them.
    pub(in crate::components::collection) fn all(frame: CollectionFrame) -> Self {
        Self { from: 0, len: frame.table.lines(), group: None }
    }

    /// Whether a line comes after them that adds a record. Groups in it have a button for that in their heading instead.
    pub(in crate::components::collection) fn adds(&self, frame: CollectionFrame) -> bool {
        let is_innermost = frame.table.spec().with(|spec| spec.groups.len()) <= self.depth();
        // An empty list has a better place to say so. An empty group has none.
        is_innermost
            && (self.len > 0 || self.group.is_some())
            && frame.table.can_add_to(self.group.as_deref().unwrap_or_default())
    }

    /// Where the line after the last one would be.
    pub(super) const fn end(&self) -> usize {
        self.from + self.len
    }

    /// How many groups all of its lines are in.
    pub(super) fn depth(&self) -> usize {
        self.group.as_ref().map_or(0, |path| path.len())
    }

    fn has(&self, line: usize) -> bool {
        (self.from..self.end()).contains(&line)
    }

    /// Its first and its last line, with the one after the records if there is one.
    pub(super) fn ends(&self, has_end: bool) -> Option<(usize, usize)> {
        let lines = self.len + usize::from(has_end);
        Some((self.from, self.from + lines.checked_sub(1)?))
    }
}

/// What a line shows. Another one of these is another content.
#[derive(Clone, PartialEq)]
pub(super) enum Item {
    /// With the group that it is in, if it is a card and its stage has several.
    Record(EntityId, Option<Path>),
    /// With what the group is made by.
    Heading(Option<Group>, Path),
    End,
}

/// What comes after the last record.
#[derive(Clone, Copy, PartialEq, Default)]
pub(super) struct End {
    /// The line that adds a record, see [`Part::adds`].
    pub(super) line: Option<usize>,
    /// How much room stays free, see [`Edges::room`](super::Edges::room).
    pub(super) room: f32,
}

impl End {
    pub(super) fn now(frame: CollectionFrame, part: &Part, room: f32) -> Self {
        Self { line: part.adds(frame).then(|| part.end()), room }
    }

    fn lines(self) -> usize {
        usize::from(self.line.is_some() || self.room > 0.0)
    }
}

/// What the scroller knows of the lines.
pub(super) struct Taken {
    others: u64,
    part: Part,
    lines: usize,
    order: Order,
}

/// What brings the lines into their order.
type Order = (Option<Formula>, Vec<Sort>, Vec<Group>);

impl Taken {
    pub(super) fn now(frame: CollectionFrame, others: Memo<u64>, part: Memo<Part>, end: Memo<End>) -> Self {
        untrack(|| {
            let order = frame.table.spec().with(|spec| (spec.filter.clone(), spec.sort.clone(), spec.groups.clone()));
            let part = part.get();
            Self { others: others.get(), lines: part.len + end.get().lines(), part, order }
        })
    }
}

/// The heading of a group, and its place among those next to it.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Heading {
    pub(super) line: usize,
    pub(super) depth: usize,
    at: u32,
    of: u32,
}

impl Heading {
    /// Those in a part.
    pub(super) fn all(frame: CollectionFrame, part: &Part) -> Arc<[Self]> {
        let is_in = |(line, _): &(usize, usize)| part.has(*line);
        let inner = |(line, depth): (usize, usize)| (line, depth - part.depth());
        let found = |shown: Shown<'_>| shown.outline.headings().filter(is_in).map(inner).collect::<Vec<_>>();
        let found = untrack(|| frame.table.read(found));
        let mut all: Vec<Self> = Vec::new();
        // For every depth, the headings that are in the same group as the last one.
        let mut open: Vec<Vec<usize>> = Vec::new();
        let close = |all: &mut Vec<Self>, open: &mut Vec<Vec<usize>>, depth: usize| {
            for group in open.drain(depth.min(open.len())..) {
                group.iter().for_each(|heading| all[*heading].of = group.len() as u32);
            }
        };
        for (line, depth) in found.unwrap_or_default() {
            close(&mut all, &mut open, depth + 1);
            open.resize(depth + 1, Vec::new());
            open[depth].push(all.len());
            all.push(Self { line, depth, at: open[depth].len() as u32, of: 0 });
        }
        close(&mut all, &mut open, 0);
        all.into()
    }
}

/// Where people were in a list that is not on the screen any more, so that they find it again as they left it.
#[derive(Clone, Copy, PartialEq, Default)]
pub(in crate::components::collection) struct Seen {
    /// The first line that they saw.
    first: Option<AnchorSnapshot>,
    /// The line that the list has gone to for them last.
    revealed: Option<ItemKey>,
}

/// What scrolls the lines. `columns` makes it one of cards next to each other.
pub(super) fn scroller(taken: &Taken, height: f32, columns: Option<Columns>, seen: Seen) -> VirtualListController {
    let usual = VirtualListControllerConfig::default();
    let config = VirtualListControllerConfig {
        item_count: taken.lines,
        item_size_estimate: height,
        sticky_mode: StickyMode::Stack { max_depth: PINNED },
        anchor: AnchorConfig {
            initial_anchor: seen.first.map_or(InitialAnchor::Start, InitialAnchor::Snapshot),
            ..usual.anchor
        },
        ..usual
    };
    let Some(Columns { width, is_rtl }) = columns else {
        return VirtualListController::new(config);
    };
    let (gap, side) = (Px16::from_f32(card::GUTTER), Px16::from_f32(SIDE));
    VirtualListController::for_grid(config, GridLayoutConfig {
        direction: if is_rtl { InlineDirection::Rtl } else { InlineDirection::Ltr },
        columns: GridColumns::AutoFit { min_item_width_px: width, max_columns: None },
        main_gap_px16: gap,
        cross_gap_px16: gap,
        // Below the last one, there is room for the shadow.
        padding_start_px16: gap,
        padding_end_px16: gap,
        cross_padding_start_px16: side,
        cross_padding_end_px16: side,
        ..GridLayoutConfig::default()
    })
}

/// Counts how often the table showed other lines.
pub(super) fn others(frame: CollectionFrame) -> Memo<u64> {
    let count = StoredValue::new(0_u64);
    Memo::new(move || {
        frame.table.read(|_| ());
        count.with_mut(|count| {
            *count += 1;
            *count
        })
    })
}

/// The line that the keys go from, if it is in the part.
pub(super) fn cursor(
    frame: CollectionFrame,
    stop: LocalSignal<Option<Stop>>,
    part: Memo<Part>,
    end: Memo<End>,
) -> Option<usize> {
    let line = match stop.get() {
        Some(Stop::New(group)) => return end.get().line.filter(|_| part.with(|part| part.group == group)),
        Some(Stop::Heading(path)) => line_of(frame, &path),
        None => {
            let at = frame.table.selection(|selection| selection.end())?.record;
            untrack(|| frame.table.read(|shown| shown.outline.line_of(at))).flatten()
        }
    };
    line.filter(|line| part.with(|part| part.has(*line)))
}

/// The line of the heading of a group.
pub(super) fn line_of(frame: CollectionFrame, path: &Path) -> Option<usize> {
    let found = |shown: Shown<'_>| {
        let mut lines = shown.outline.headings().filter(|(_, depth)| depth + 1 == path.len()).map(|(line, _)| line);
        lines.find(|line| shown.outline.path(shown.view, *line) == **path)
    };
    untrack(|| frame.table.read(found)).flatten()
}

impl List {
    /// How many columns a place of the scroller takes up. Only cards share a row.
    pub(super) fn span(self, place: usize, columns: usize) -> usize {
        let line = self.line_at(place);
        let is_heading = self.headings.with_untracked(|all| all.binary_search_by_key(&line, |heading| heading.line).is_ok());
        if is_heading || line >= self.now(Part::end) { columns } else { 1 }
    }

    /// What the scroller shows. This is behind [`part`](Self::part) until it takes the lines in.
    pub(super) fn now<R>(self, read: impl FnOnce(&Part) -> R) -> R {
        self.taken.with(|taken| read(&taken.part))
    }

    /// The line of the table at a place in the scroller.
    pub(super) fn line_at(self, place: usize) -> usize {
        self.now(|part| part.from) + place
    }

    /// The place of a line in the scroller.
    pub(super) fn place_of(self, line: usize) -> usize {
        line.saturating_sub(self.now(|part| part.from))
    }

    /// Follows the table, and goes where people go.
    pub(in crate::components::collection) fn follow(self) {
        let (frame, table, scroller) = (self.frame, self.frame.table, self.scroller);
        create_effect(move || {
            self.others.get();
            self.end.get();
            untrack(|| self.take_in());
        });
        let is_new = StoredValue::new(false);
        create_effect(move || {
            let place = table.place_to_reveal();
            // A list that comes onto the screen shows the line where people are, but they did not go there just now.
            let is_new = is_new.with_mut(|is_new| std::mem::replace(is_new, true));
            let Some((line, _)) = place else {
                return;
            };
            if is_new {
                self.stop.set(None);
            }
            untrack(|| {
                let is_known = !is_new && (self.stop.with(Option::is_some) || self.seen.revealed == Some(self.key(line)));
                if !is_known && self.part.with(|part| part.has(line)) {
                    self.reveal(line);
                }
            });
        });
        // Keeps the title that is edited on the screen, also when a keyboard takes room. If people scroll it away
        // themselves, the edit ends and what they typed is kept.
        let edited = Memo::new(move || {
            let editing = table.editing()?;
            Some((self.cursor.get()?, editing.field))
        });
        create_effect(move || {
            scroller.viewport_main().get();
            let Some((line, field)) = edited.get() else {
                return;
            };
            untrack(|| {
                let title = self.fields.with(|fields| fields.title.as_ref().map(|title| title.id.clone()));
                // The list has no place to edit other fields, as when a table with an open editor becomes a list.
                if title == Some(field) { self.reveal(line) } else { table.leave() }
            });
        });
        create_effect(move || {
            let (offset, room) = (scroller.scroll_offset().get(), f64::from(scroller.viewport_main().get()));
            let is_away = |(line, _): (usize, String)| !self.is_seen(line, offset, room);
            if room > 0.0 && untrack(|| edited.get().is_some_and(is_away)) {
                untrack(|| table.leave());
                frame.focus();
            }
        });
        create_effect(move || {
            scroller.scroll_offset().get();
            untrack(|| self.put_back());
        });
        create_effect(move || {
            let (room, extent) = (scroller.viewport_main().get(), scroller.total_extent().get());
            let lines = self.taken.with(|taken| taken.lines);
            // The last line of a page is the first of the next, so that people see where they are.
            let page = f64::from(room) * lines as f64 / extent - 1.0;
            // In a board, that is one of the stage that people are in.
            let is_here = room > 0.0 && (self.is_whole() || self.cursor.get().is_some());
            if page.is_finite() && is_here {
                frame.page.set(page.max(1.0) as usize);
            }
        });
    }

    /// Keeps the card in the hand mounted, also when it is scrolled away.
    pub(in crate::components::collection) fn follow_hand(self, cards: Cards) {
        create_effect(move || self.scroller.keep(cards.drag.kept()));
    }

    /// Follows what the board around the cards does.
    pub(super) fn follow_cards(self, cards: Cards) {
        self.follow_hand(cards);
        // The table only knows of the records that people go to.
        create_effect(move || {
            if self.stop.with(Option::is_some) && let Some(line) = untrack(|| self.cursor.get()) {
                untrack(|| self.reveal(line));
            }
        });
        // Only the list that has the line knows whether it is on the screen.
        create_effect(move || {
            if let Some(line) = self.cursor.get() {
                let at = self.place_of(line);
                self.is_there.set_if_changed(self.scroller.visible_range().get().contains(&at));
            }
        });
    }

    /// Tells where people are in the list whenever that changes, for the next one that shows the same lines.
    pub(in crate::components::collection) fn on_seen(self, hears: impl Fn(Seen) + 'static) {
        let scroller = self.scroller;
        // The first line that they see, and where it starts above the edge.
        let first = Memo::new(move || {
            let (range, offset) = (scroller.visible_range().get(), scroller.scroll_offset().get());
            let first = untrack(|| {
                range.into_iter().find_map(|at| {
                    let place = scroller.item_frame(at)?;
                    let start = place.main_offset_px16.to_f64() - offset;
                    (start + f64::from(place.main_size_px16.to_f32()) > 0.0).then_some((at, (start * 16.0).round() as i64))
                })
            });
            // At the top, people see what comes there.
            first.filter(|_| offset > 0.0)
        });
        // A name takes more than a frame has to spare, so it is made once for each line and not each time it moves.
        let at = Memo::new(move || first.get().map(|(at, _)| at));
        let key = Memo::new(move || {
            self.shown.get();
            at.get().map(|at| self.key(self.line_at(at)))
        });
        let revealed = Memo::new(move || {
            self.shown.get();
            self.frame.table.place_to_reveal().map(|(line, _)| self.key(line))
        });
        create_effect(move || {
            let seen = Seen {
                first: first.get().zip(key.get()).map(|((last_index, edge_offset_px16), key)| AnchorSnapshot {
                    key,
                    last_index,
                    edge_offset_px16,
                    anchor_end_edge: false,
                }),
                revealed: revealed.get(),
            };
            // Else it is still on its way to where they were before.
            if scroller.reveal_phase().get() != RevealPhase::Settling {
                hears(seen);
            }
        });
    }

    /// Which totals the heading of a group has room for.
    pub(in crate::components::collection) fn room(self) -> Room {
        let above = self.fields.with(|fields| fields.end.as_ref().map(|field| field.id.clone()));
        Room { above, is_narrow: !self.is_whole() || !self.is_wide.get() }
    }

    /// Whether people see the title in a line. The scroller also has lines just outside of what they see, and headings
    /// stay above the lines of their group.
    fn is_seen(self, line: usize, offset: f64, room: f64) -> bool {
        let Some(place) = self.scroller.item_frame(self.place_of(line)) else {
            return false;
        };
        let pinned = self.headings.with_untracked(|headings| {
            let above = headings.partition_point(|heading| heading.line < line);
            let mut inner = usize::from(PINNED);
            // From the closest one on, each one that is further out than the last.
            let around = headings[..above].iter().rev().filter(|heading| {
                let is_around = heading.depth < inner;
                inner = inner.min(heading.depth);
                is_around
            });
            around.map(|heading| f64::from(self.scroller.item_size(self.place_of(heading.line)))).sum::<f64>()
        });
        let (start, height) = (place.main_offset_px16.to_f64(), f64::from(place.main_size_px16.to_f32()));
        let middle = start + height.min(room - pinned) / 2.0;
        middle > offset + pinned && middle < offset + room
    }

    /// Gives the scroller the lines that the table shows now. Those on the screen stay where they are.
    fn take_in(self) {
        let now = Taken::now(self.frame, self.others, self.part, self.end);
        let (is_new, is_ordered_new) = self.taken.with_mut(|taken| {
            let is_new = (taken.others, taken.lines) != (now.others, now.lines);
            let is_ordered_new = taken.order != now.order;
            *taken = now;
            (is_new, is_ordered_new)
        });
        if !is_new {
            return;
        }
        let is_at_top = self.scroller.scroll_offset().get() <= 0.0;
        let lines = self.taken.with(|taken| taken.lines);
        batch(|| {
            self.headings.set(self.now(|part| Heading::all(self.frame, part)));
            self.scroller.replace_items(lines);
            self.shown.with_mut(|times| *times += 1);
        });
        // What comes above the first line is something people want to see. In another order, nothing is where it was.
        if is_ordered_new || (is_at_top && self.scroller.scroll_offset().get() > 0.0) {
            self.scroller.scroll_to_start();
        }
    }

    /// Scrolls just as far as it takes to see a line.
    pub(super) fn reveal(self, line: usize) {
        self.take_in();
        self.scroller.scroll_to_index(self.place_of(line), ScrollAlign::Nearest);
    }

    /// What is in a line. The caller runs again when the scroller has other lines.
    pub(super) fn item(self, line: usize) -> Option<Item> {
        self.shown.get();
        let (end, depth) = self.now(|part| (part.end(), part.depth()));
        if line >= end {
            return (line == end).then_some(Item::End);
        }
        untrack(|| {
            self.frame.table.line(line, |shown, found| match found {
                Line::Record { id, .. } => {
                    let has_groups = self.cards.is_some() && shown.view.spec().groups.len() > depth;
                    Item::Record(id.clone(), has_groups.then(|| shown.outline.path(shown.view, line).into()))
                }
                Line::Heading { depth, .. } => {
                    let group = shown.view.spec().groups.get(depth).cloned();
                    Item::Heading(group, shown.outline.path(shown.view, line).into())
                }
            })
        })
    }

    /// Names a line, so that the scroller finds it again among others.
    pub(super) fn key(self, line: usize) -> ItemKey {
        let is_there = self.now(|part| part.has(line));
        let key = untrack(|| self.frame.table.read(|shown| shown.outline.key(shown.view, line)).filter(|_| is_there));
        ItemKey::from_hash(&key.unwrap_or_default())
    }

    /// The place of a line among those of its group, from 1 on, and how many these are. Nothing if records are below
    /// others, where that would take a look at all of them.
    pub(super) fn place(self, line: usize) -> (u32, u32) {
        self.shown.get();
        let table = self.frame.table;
        let (first, lines) = self.now(|part| (part.from, part.end()));
        self.headings.with(|headings| {
            let next = headings.partition_point(|heading| heading.line <= line);
            let above = next.checked_sub(1).map(|at| headings[at]);
            if let Some(Heading { at, of, .. }) = above.filter(|heading| heading.line == line) {
                return (at, of);
            }
            if table.spec().with(|spec| spec.nest.is_some()) || line >= lines {
                return (0, 0);
            }
            let from = above.map_or(first, |heading| heading.line + 1);
            let to = headings.get(next).map_or(lines, |heading| heading.line);
            ((line + 1 - from) as u32, (to - from) as u32)
        })
    }

    /// The place of a record below others, and what is below it. The caller runs again when that changes.
    pub(super) fn found(self, line: usize) -> Option<Found> {
        self.shown.get();
        untrack(|| {
            self.frame.table.line(line, |_, found| match found {
                Line::Record { at, depth, children, is_open, is_match, .. } => {
                    Some(Found { at, depth, has_children: children > 0, is_open, is_match })
                }
                Line::Heading { .. } => None,
            })
        })
        .flatten()
    }
}

/// Where a record stands.
#[derive(Clone, Copy, PartialEq, Default)]
pub(super) struct Found {
    /// Its place among all records.
    pub(super) at: usize,
    /// How many records it is under.
    pub(super) depth: usize,
    pub(super) has_children: bool,
    pub(super) is_open: bool,
    /// Whether the filter lets it in, or it is only there for one below it.
    pub(super) is_match: bool,
}
