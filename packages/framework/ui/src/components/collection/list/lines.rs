//! The lines of the table in the scroller: which there are, and which of them people see.

use std::sync::Arc;

use nativeview_collection_view::prelude::{Formula, Group, Line, Shown, Sort};
use nativeview_query::EntityId;
use nativeview_reactive::{LocalSignal, Memo, StoredValue, batch, create_effect, untrack};
use nativeview_virtual_list::{ItemKey, ScrollAlign, StickyMode, VirtualListController, VirtualListControllerConfig};

use super::{List, Path, Stop};
use crate::components::collection::CollectionFrame;

/// How high most lines are, before the scale of the text.
pub(super) const HEIGHT: f32 = 62.0;
/// Headings of more groups in groups than this do not stay at the top, or they would leave no room on a phone.
const PINNED: u16 = 2;

/// What a line shows. Another one of these is another content.
#[derive(Clone, PartialEq)]
pub(super) enum Item {
    Record(EntityId),
    /// With what the group is made by.
    Heading(Option<Group>, Path),
    End,
}

/// What comes after the last record.
#[derive(Clone, Copy, PartialEq, Default)]
pub(super) struct End {
    /// The line that adds a record. Groups have a button for that in their heading instead.
    pub(super) line: Option<usize>,
    /// How much room stays free, see [`Edges::room`](super::Edges::room).
    pub(super) room: f32,
}

impl End {
    pub(super) fn now(frame: CollectionFrame, room: f32) -> Self {
        let table = frame.table;
        let is_grouped = table.spec().with(|spec| !spec.groups.is_empty());
        let has_line = !is_grouped && table.rules(|rules| rules.add);
        // An empty list has a better place to say so.
        Self { line: Some(table.lines()).filter(|lines| *lines > 0 && has_line), room }
    }

    fn lines(self) -> usize {
        usize::from(self.line.is_some() || self.room > 0.0)
    }
}

/// What the scroller knows of the lines.
pub(super) struct Taken {
    others: u64,
    lines: usize,
    order: Order,
}

/// What brings the lines into their order.
type Order = (Option<Formula>, Vec<Sort>, Vec<Group>);

impl Taken {
    pub(super) fn now(frame: CollectionFrame, others: Memo<u64>, end: Memo<End>) -> Self {
        untrack(|| {
            let order = frame.table.spec().with(|spec| (spec.filter.clone(), spec.sort.clone(), spec.groups.clone()));
            Self { others: others.get(), lines: frame.table.lines() + end.get().lines(), order }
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
    pub(super) fn all(frame: CollectionFrame) -> Arc<[Self]> {
        let found = untrack(|| frame.table.read(|shown| shown.outline.headings().collect::<Vec<_>>()));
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

pub(super) fn scroller(taken: &Taken) -> VirtualListController {
    VirtualListController::new(VirtualListControllerConfig {
        item_count: taken.lines,
        item_size_estimate: HEIGHT,
        sticky_mode: StickyMode::Stack { max_depth: PINNED },
        ..VirtualListControllerConfig::default()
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

/// The line that the keys go from.
pub(super) fn cursor(frame: CollectionFrame, stop: LocalSignal<Option<Stop>>, end: Memo<End>) -> Option<usize> {
    match stop.get() {
        Some(Stop::New) => end.get().line,
        Some(Stop::Heading(path)) => line_of(frame, &path),
        None => {
            let at = frame.table.selection(|selection| selection.end())?.record;
            untrack(|| frame.table.read(|shown| shown.outline.line_of(at))).flatten()
        }
    }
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
    /// Follows the table, and goes where people go.
    pub(super) fn follow(self) {
        let (frame, table, scroller) = (self.frame, self.frame.table, self.scroller);
        create_effect(move || {
            self.others.get();
            self.end.get();
            untrack(|| self.take_in());
        });
        create_effect(move || {
            if let Some((line, _)) = table.place_to_reveal() {
                self.stop.set(None);
                untrack(|| self.reveal(line));
            }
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
            let (room, extent, lines) = (scroller.viewport_main().get(), scroller.total_extent().get(), self.taken.with(|taken| taken.lines));
            // The last line of a page is the first of the next, so that people see where they are.
            let page = f64::from(room) * lines as f64 / extent - 1.0;
            if page.is_finite() {
                frame.page.set(page.max(1.0) as usize);
            }
        });
    }

    /// Whether people see the title in a line. The scroller also has lines just outside of what they see, and headings
    /// stay above the lines of their group.
    fn is_seen(self, line: usize, offset: f64, room: f64) -> bool {
        let Some(place) = self.scroller.item_frame(line) else {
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
            around.map(|heading| f64::from(self.scroller.item_size(heading.line))).sum::<f64>()
        });
        let (start, height) = (place.main_offset_px16.to_f64(), f64::from(place.main_size_px16.to_f32()));
        let middle = start + height.min(room - pinned) / 2.0;
        middle > offset + pinned && middle < offset + room
    }

    /// Gives the scroller the lines that the table shows now. Those on the screen stay where they are.
    fn take_in(self) {
        let now = Taken::now(self.frame, self.others, self.end);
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
            self.headings.set(Heading::all(self.frame));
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
        self.scroller.scroll_to_index(line, ScrollAlign::Nearest);
    }

    /// What is in a line. The caller runs again when the scroller has other lines.
    pub(super) fn item(self, line: usize) -> Option<Item> {
        self.shown.get();
        let table = self.frame.table;
        untrack(|| {
            let found = table.line(line, |shown, found| match found {
                Line::Record { id, .. } => Item::Record(id.clone()),
                Line::Heading { depth, .. } => {
                    let group = shown.view.spec().groups.get(depth).cloned();
                    Item::Heading(group, shown.outline.path(shown.view, line).into())
                }
            });
            found.or_else(|| (line == table.lines()).then_some(Item::End))
        })
    }

    /// Names a line, so that the scroller finds it again among others.
    pub(super) fn key(self, line: usize) -> ItemKey {
        let key = untrack(|| self.frame.table.read(|shown| shown.outline.key(shown.view, line)));
        ItemKey::from_hash(&key.unwrap_or_default())
    }

    /// The place of a line among those of its group, from 1 on, and how many these are. Nothing if records are below
    /// others, where that would take a look at all of them.
    pub(super) fn place(self, line: usize) -> (u32, u32) {
        self.shown.get();
        let table = self.frame.table;
        let lines = untrack(|| table.lines());
        self.headings.with(|headings| {
            let next = headings.partition_point(|heading| heading.line <= line);
            let above = next.checked_sub(1).map(|at| headings[at]);
            if let Some(Heading { at, of, .. }) = above.filter(|heading| heading.line == line) {
                return (at, of);
            }
            if table.spec().with(|spec| spec.nest.is_some()) || line >= lines {
                return (0, 0);
            }
            let from = above.map_or(0, |heading| heading.line + 1);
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
