//! A view as lines from top to bottom, for everything that scrolls: [`Outline`].

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use nativeview_query::{EntityId, EntityValue};

use crate::read::{GroupRef, ViewRef, id_of};

const NO_PARENT: usize = usize::MAX;

/// The lines of a view: a heading for every group, and below it its records, unless people closed it. Records that
/// others stand below can be closed too, see [`ViewSpec::nest`](crate::ViewSpec::nest).
///
/// It knows how many lines there are and what is in each of them without a list of all, so that a table of 100,000
/// records costs as much as its groups. While records are closed, it looks for them among all that are shown. Call
/// [`update`](Self::update) when the [`revision`](ViewRef::revision) of the view changes.
#[derive(Debug, Clone, Default)]
pub struct Outline {
    /// The groups that people closed, by the bytes of their paths.
    closed: HashMap<Box<[u8]>, Box<[EntityValue]>>,
    /// Records that people closed.
    closed_records: HashSet<EntityId>,
    /// One bit for each row of the collection, set if it is one of those. Empty if none is closed.
    closed_rows: Vec<u64>,
    sections: Vec<Section>,
    /// Those of one section next to each other, or of the whole view if it has no groups.
    folds: Vec<Fold>,
    lines: usize,
    records: usize,
}

/// A group and what is shown of it.
#[derive(Debug, Clone, Copy)]
struct Section {
    /// Its first line.
    line: usize,
    /// How many records stand above it.
    record: usize,
    /// How many of its records are shown right below the heading.
    len: usize,
    /// Its first fold, and the one after its last.
    folds: (usize, usize),
    /// The section it is in, and its place there.
    parent: usize,
    at: usize,
    depth: usize,
    is_open: bool,
}

/// Records next to each other that are not shown, because the one in front of them is closed.
#[derive(Debug, Clone, Copy)]
struct Fold {
    /// The place of the first of them in the group.
    from: usize,
    /// How many records of the group are shown above them.
    shown: usize,
    /// How many are not shown up to the last of them.
    hidden: usize,
}

/// One line of an [`Outline`].
#[derive(Debug, Clone, Copy)]
pub enum Line<'a> {
    /// The heading of a group.
    Heading {
        /// The group.
        group: GroupRef<'a>,
        /// How many groups it is in.
        depth: usize,
        /// Whether what is in it is shown.
        is_open: bool,
    },
    /// A record.
    Record {
        /// Its id.
        id: &'a EntityId,
        /// How many records stand above it. Headings do not count.
        at: usize,
        /// How many records it is under.
        depth: usize,
        /// How many records the view has right under it.
        children: usize,
        /// Whether those are shown.
        is_open: bool,
        /// Whether the filter lets it in. If not, it is only here because of what is below it, see
        /// [`ViewRef::is_match`].
        is_match: bool,
    },
}

impl Outline {
    /// Takes in what the view shows now. Costs as much as there are groups.
    pub fn update(&mut self, view: ViewRef<'_>) {
        self.sections.clear();
        self.folds.clear();
        (self.lines, self.records) = (0, 0);
        self.closed_rows.clear();
        if view.nest().is_some() && !self.closed_records.is_empty() {
            self.closed_rows.resize(view.collection.ids.len().div_ceil(64), 0);
            for row in self.closed_records.iter().filter_map(|record| view.collection.rows.get(record)) {
                self.closed_rows[*row as usize / 64] |= 1 << (row % 64);
            }
        }
        let root = view.root();
        if root.is_innermost() {
            self.records = self.fold(view, root);
            self.lines = self.records;
        } else {
            self.add_groups(view, root, NO_PARENT, 0, &mut Vec::new());
        }
    }

    /// Leaves out what is below closed records of a group, and returns how many records are left.
    fn fold(&mut self, view: ViewRef<'_>, group: GroupRef<'_>) -> usize {
        let rows = group.rows();
        let Some(nest) = view.nest().filter(|_| !self.closed_rows.is_empty()) else {
            return rows.len();
        };
        let is_closed = |row: u32| self.closed_rows[row as usize / 64] & (1 << (row % 64)) != 0;
        let (mut at, mut hidden) = (0, 0);
        while let Some(row) = rows.get(at) {
            at += 1;
            let below = if is_closed(*row) { nest.below(*row) } else { 0 };
            if below > 0 {
                let (from, shown) = (at, at - hidden);
                hidden += below;
                self.folds.push(Fold { from, shown, hidden });
                at += below;
            }
        }
        rows.len() - hidden
    }

    fn folds_of(&self, section: Option<usize>) -> &[Fold] {
        section.map_or(&self.folds, |section| {
            let (from, to) = self.sections[section].folds;
            &self.folds[from..to]
        })
    }

    /// The place in its group of the record that so many others of the group are shown above.
    fn place_of(&self, section: Option<usize>, shown: usize) -> usize {
        let folds = self.folds_of(section);
        let above = folds.partition_point(|fold| fold.shown <= shown).checked_sub(1);
        shown + above.map_or(0, |fold| folds[fold].hidden)
    }

    /// How many records of the group are shown above the one at this place, and whether it is shown itself. If not, it
    /// is the place of the closed one it is below.
    fn shown_at(&self, section: Option<usize>, place: usize) -> (usize, bool) {
        let folds = self.folds_of(section);
        match folds.partition_point(|fold| fold.from <= place).checked_sub(1).map(|fold| folds[fold]) {
            Some(Fold { shown, hidden, .. }) if place < shown + hidden => (shown - 1, false),
            Some(Fold { hidden, .. }) => (place - hidden, true),
            None => (place, true),
        }
    }

    fn add_groups(
        &mut self,
        view: ViewRef<'_>,
        group: GroupRef<'_>,
        parent: usize,
        depth: usize,
        path: &mut Vec<u8>,
    ) {
        for (at, group) in group.groups().enumerate() {
            let above = path.len();
            // Most of the time everything is open, and nobody has to know what the group is called.
            let is_open = self.closed.is_empty() || {
                push_value(path, &group.value());
                !self.closed.contains_key(path.as_slice())
            };
            let folds = self.folds.len();
            let len = if is_open && group.is_innermost() { self.fold(view, group) } else { 0 };
            self.sections.push(Section {
                line: self.lines,
                record: self.records,
                len,
                folds: (folds, self.folds.len()),
                parent,
                at,
                depth,
                is_open,
            });
            self.lines += 1 + len;
            self.records += len;
            if is_open && !group.is_innermost() {
                self.add_groups(view, group, self.sections.len() - 1, depth + 1, path);
            }
            path.truncate(above);
        }
    }

    /// How many lines there are.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.lines
    }

    /// Whether there are none.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.lines == 0
    }

    /// How many of the lines are records. One that is in several groups counts in each of them.
    #[must_use]
    pub const fn records(&self) -> usize {
        self.records
    }

    /// What is in a line.
    #[must_use]
    pub fn line<'a>(&self, view: ViewRef<'a>, line: usize) -> Option<Line<'a>> {
        if line >= self.lines {
            return None;
        }
        let Some(section) = self.section_by(|section| section.line <= line) else {
            return self.record_line(view, None, line);
        };
        let (group, shown) = (self.group(view, section)?, self.sections[section]);
        Some(match line - shown.line {
            0 => Line::Heading {
                group,
                depth: shown.depth,
                is_open: shown.is_open,
            },
            below => self.record_line(view, Some(section), below - 1)?,
        })
    }

    fn record_line<'a>(&self, view: ViewRef<'a>, section: Option<usize>, shown: usize) -> Option<Line<'a>> {
        let group = section.map_or(Some(view.root()), |section| self.group(view, section))?;
        let row = *group.rows().get(self.place_of(section, shown))?;
        let id = id_of(&view.collection.ids, row);
        let nest = view.nest();
        Some(Line::Record {
            id,
            at: section.map_or(0, |section| self.sections[section].record) + shown,
            depth: nest.map_or(0, |nest| nest.way_up(row).count() - 1),
            children: nest.map_or(0, |nest| nest.children(row)),
            is_open: self.is_record_open(id),
            is_match: nest.is_none_or(|nest| nest.is_match(row)),
        })
    }

    /// The record with so many others above it.
    #[must_use]
    pub fn record<'a>(&self, view: ViewRef<'a>, at: usize) -> Option<&'a EntityId> {
        match self.section_of(at)? {
            None => view.root().record(self.place_of(None, at)),
            Some(section) => {
                let place = self.place_of(Some(section), at - self.sections[section].record);
                self.group(view, section)?.record(place)
            }
        }
    }

    /// The line a record is in.
    #[must_use]
    pub fn line_of(&self, at: usize) -> Option<usize> {
        Some(match self.section_of(at)? {
            None => at,
            Some(section) => {
                let section = self.sections[section];
                section.line + 1 + at - section.record
            }
        })
    }

    /// The line that a line is right below: that of the record above it, and else the heading of its group. For a
    /// heading, it is that of the group it is in.
    #[must_use]
    pub fn above(&self, view: ViewRef<'_>, line: usize) -> Option<usize> {
        if line >= self.lines {
            return None;
        }
        let section = self.section_by(|section| section.line <= line);
        let heading = section.map(|section| self.sections[section]);
        if let Some(Section { parent, .. }) = heading.filter(|heading| heading.line == line) {
            return (parent != NO_PARENT).then(|| self.sections[parent].line);
        }
        let group = section.map_or(Some(view.root()), |section| self.group(view, section))?;
        let first = heading.map_or(0, |heading| heading.line + 1);
        let row = *group.rows().get(self.place_of(section, line - first))?;
        match view.nest().and_then(|nest| nest.above(row)) {
            // What is above something that is shown is shown too.
            Some(above) => {
                let place = group.position(id_of(&view.collection.ids, above))?;
                Some(first + self.shown_at(section, place).0)
            }
            None => heading.map(|heading| heading.line),
        }
    }

    /// Where a record stands, close to where it was before if it is in several groups.
    ///
    /// `None` if the view does not show it, or its group or a record above it is closed.
    #[must_use]
    pub fn find(&self, view: ViewRef<'_>, id: &EntityId, before: usize) -> Option<usize> {
        self.stand_in(view, id, before).filter(|(_, is_shown)| *is_shown).map(|(at, _)| at)
    }

    /// Like [`find`](Self::find), but for a record below a closed one it gives the place of that one, and `false`.
    pub(crate) fn stand_in(&self, view: ViewRef<'_>, id: &EntityId, before: usize) -> Option<(usize, bool)> {
        if self.sections.is_empty() {
            return Some(self.shown_at(None, view.root().position(id)?));
        }
        let places = self.sections.iter().enumerate().filter(|(_, section)| section.len > 0);
        let places = places.filter_map(|(at, section)| {
            let (shown, is_shown) = self.shown_at(Some(at), self.group(view, at)?.position(id)?);
            Some((section.record + shown, is_shown))
        });
        places.min_by_key(|(at, is_shown)| (!is_shown, at.abs_diff(before)))
    }

    /// The values of the group a line belongs to, as [`Collection::place`](crate::Collection::place) needs them.
    #[must_use]
    pub fn path(&self, view: ViewRef<'_>, line: usize) -> Vec<EntityValue> {
        let mut path = Vec::new();
        let mut section = self.section_by(|section| section.line <= line).filter(|_| line < self.lines);
        while let Some(at) = section {
            path.extend(self.group(view, at).map(|group| group.value()));
            section = Some(self.sections[at].parent).filter(|parent| *parent != NO_PARENT);
        }
        path.reverse();
        path
    }

    /// Bytes that name what is in a line: the same record in the same group has the same ones in every line, and
    /// everything else has others. Lists need them to keep what is on the screen in place. Empty if there is no line.
    #[must_use]
    pub fn key(&self, view: ViewRef<'_>, line: usize) -> Vec<u8> {
        let mut key = key_of(&self.path(view, line));
        if let Some(Line::Record { id, .. }) = self.line(view, line) {
            push(&mut key, 6, id.as_str().as_bytes());
        }
        key
    }

    /// The lines that are headings of groups, from top to bottom, and how many groups each of these is in.
    pub fn headings(&self) -> impl ExactSizeIterator<Item = (usize, usize)> + '_ {
        self.sections.iter().map(|section| (section.line, section.depth))
    }

    /// The lines of each outermost group with its heading first, from top to bottom: what a board has next to each
    /// other. None without groups.
    pub fn lanes(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        let starts = || self.sections.iter().filter(|section| section.depth == 0).map(|section| section.line);
        starts().zip(starts().skip(1).chain([self.lines])).map(|(from, to)| from..to)
    }

    /// Whether a group is open.
    #[must_use]
    pub fn is_open(&self, path: &[EntityValue]) -> bool {
        !self.closed.contains_key(key_of(path).as_slice())
    }

    /// Opens or closes a group, and says whether that is something new. Call [`update`](Self::update) afterwards.
    ///
    /// It stays closed if it is gone for a while, as when its last record moves out and another one in.
    pub fn set_open(&mut self, path: &[EntityValue], open: bool) -> bool {
        let key = key_of(path);
        let before = if open { self.closed.remove(key.as_slice()) } else { self.closed.insert(key.into(), path.into()) };
        before.is_some() == open
    }

    /// Whether what is below a record is shown.
    #[must_use]
    pub fn is_record_open(&self, record: &EntityId) -> bool {
        !self.closed_records.contains(record)
    }

    /// Shows or hides what is below a record, wherever it stands, and says whether that is something new. Call
    /// [`update`](Self::update) afterwards.
    ///
    /// It stays closed if nothing is below it for a while.
    pub fn set_record_open(&mut self, record: &EntityId, open: bool) -> bool {
        if open { self.closed_records.remove(record) } else { self.closed_records.insert(record.clone()) }
    }

    /// Records have other ids now, as new ones do once the server knows them. `id` gives those that have.
    pub fn rename(&mut self, id: impl Fn(&EntityId) -> Option<EntityId>) {
        let new: Vec<_> = self.closed_records.iter().filter_map(|old| Some((old.clone(), id(old)?))).collect();
        for (old, new) in new {
            self.closed_records.remove(&old);
            self.closed_records.insert(new);
        }
        // Records can divide others into groups.
        let mut old = Vec::new();
        for (key, path) in &mut self.closed {
            if path.iter_mut().fold(false, |any, value| value.rename_refs(&id) | any) {
                old.push(key.clone());
            }
        }
        for path in old.iter().filter_map(|key| self.closed.remove(key)).collect::<Vec<_>>() {
            self.closed.insert(key_of(&path).into(), path);
        }
    }

    /// Opens all groups and records.
    pub fn open_all(&mut self) {
        self.closed.clear();
        self.closed_records.clear();
    }

    /// The last section that is not past something.
    fn section_by(&self, reached: impl Fn(&Section) -> bool) -> Option<usize> {
        self.sections.partition_point(reached).checked_sub(1)
    }

    /// The section a record is in. `Some(None)` if there are no groups, `None` if there is no such record.
    fn section_of(&self, at: usize) -> Option<Option<usize>> {
        (at < self.records).then(|| {
            // Sections without records start where the next one does, so the last one is the one.
            self.section_by(|section| section.record <= at)
        })
    }

    fn group<'a>(&self, view: ViewRef<'a>, section: usize) -> Option<GroupRef<'a>> {
        let Section { parent, at, .. } = *self.sections.get(section)?;
        let around = if parent == NO_PARENT { view.root() } else { self.group(view, parent)? };
        around.group_at(at)
    }
}

fn key_of(path: &[EntityValue]) -> Vec<u8> {
    let mut key = Vec::new();
    path.iter().for_each(|value| push_value(&mut key, value));
    key
}

/// Writes the value of a group so that different paths are different.
fn push_value(key: &mut Vec<u8>, value: &EntityValue) {
    let mut push = |kind, bytes: &[u8]| push(key, kind, bytes);
    match value {
        EntityValue::Bool(value) => push(1, &[u8::from(*value)]),
        EntityValue::Int(value) => push(2, &value.to_le_bytes()),
        EntityValue::Float(value) => push(3, &value.to_bits().to_le_bytes()),
        EntityValue::Text(value) => push(4, value.as_bytes()),
        EntityValue::Ref(id) => push(5, id.as_str().as_bytes()),
        // Groups have no other values.
        _ => push(0, &[]),
    }
}

fn push(key: &mut Vec<u8>, kind: u8, bytes: &[u8]) {
    key.push(kind);
    key.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
    key.extend_from_slice(bytes);
}
