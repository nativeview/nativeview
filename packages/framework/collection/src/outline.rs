//! A view as lines from top to bottom, for everything that scrolls: [`Outline`].

use std::collections::HashSet;

use nativeview_query::{EntityId, EntityValue};

use crate::read::{GroupRef, ViewRef};

const NO_PARENT: usize = usize::MAX;

/// The lines of a view: a heading for every group, and below it its records, unless people closed it.
///
/// It knows how many lines there are and what is in each of them without a list of all, so that a table of 100,000
/// records costs as much as its groups. Call [`update`](Self::update) when the
/// [`revision`](ViewRef::revision) of the view changes.
#[derive(Debug, Clone, Default)]
pub struct Outline {
    /// Paths of the groups that people closed.
    closed: HashSet<Box<[u8]>>,
    sections: Vec<Section>,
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
    /// The section it is in, and its place there.
    parent: usize,
    at: usize,
    depth: usize,
    is_open: bool,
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
    },
}

impl Outline {
    /// Takes in what the view shows now. Costs as much as there are groups.
    pub fn update(&mut self, view: ViewRef<'_>) {
        self.sections.clear();
        (self.lines, self.records) = (0, 0);
        let root = view.root();
        if root.is_innermost() {
            self.records = root.len();
            self.lines = self.records;
        } else {
            self.add_groups(root, NO_PARENT, 0, &mut Vec::new());
        }
    }

    fn add_groups(&mut self, group: GroupRef<'_>, parent: usize, depth: usize, path: &mut Vec<u8>) {
        for (at, group) in group.groups().enumerate() {
            let above = path.len();
            // Most of the time everything is open, and nobody has to know what the group is called.
            let is_open = self.closed.is_empty() || {
                push_value(path, &group.value());
                !self.closed.contains(path.as_slice())
            };
            let len = if is_open && group.is_innermost() { group.len() } else { 0 };
            self.sections.push(Section {
                line: self.lines,
                record: self.records,
                len,
                parent,
                at,
                depth,
                is_open,
            });
            self.lines += 1 + len;
            self.records += len;
            if is_open && !group.is_innermost() {
                self.add_groups(group, self.sections.len() - 1, depth + 1, path);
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
            return Some(Line::Record { id: view.root().record(line)?, at: line });
        };
        let (group, shown) = (self.group(view, section)?, self.sections[section]);
        Some(match line - shown.line {
            0 => Line::Heading {
                group,
                depth: shown.depth,
                is_open: shown.is_open,
            },
            below => Line::Record {
                id: group.record(below - 1)?,
                at: shown.record + below - 1,
            },
        })
    }

    /// The record with so many others above it.
    #[must_use]
    pub fn record<'a>(&self, view: ViewRef<'a>, at: usize) -> Option<&'a EntityId> {
        match self.section_of(at)? {
            None => view.root().record(at),
            Some(section) => self.group(view, section)?.record(at - self.sections[section].record),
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

    /// Where a record stands, close to where it was before if it is in several groups.
    ///
    /// `None` if the view does not show it, or its group is closed.
    #[must_use]
    pub fn find(&self, view: ViewRef<'_>, id: &EntityId, before: usize) -> Option<usize> {
        if self.sections.is_empty() {
            return view.root().position(id);
        }
        let places = self.sections.iter().enumerate().filter(|(_, section)| section.len > 0);
        places
            .filter_map(|(at, section)| Some(section.record + self.group(view, at)?.position(id)?))
            .min_by_key(|at| at.abs_diff(before))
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

    /// Whether a group is open.
    #[must_use]
    pub fn is_open(&self, path: &[EntityValue]) -> bool {
        !self.closed.contains(key_of(path).as_slice())
    }

    /// Opens or closes a group, and says whether that is something new. Call [`update`](Self::update) afterwards.
    ///
    /// It stays closed if it is gone for a while, as when its last record moves out and another one in.
    pub fn set_open(&mut self, path: &[EntityValue], open: bool) -> bool {
        let key = key_of(path);
        if open { self.closed.remove(key.as_slice()) } else { self.closed.insert(key.into()) }
    }

    /// Opens all groups.
    pub fn open_all(&mut self) {
        self.closed.clear();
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
    let mut push = |kind: u8, bytes: &[u8]| {
        key.push(kind);
        key.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        key.extend_from_slice(bytes);
    };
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
