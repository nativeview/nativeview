//! Which fields a line shows, and where: [`Fields`].

use std::rc::Rc;

use nativeview_collection_view::prelude::{Field, FieldType, Group, GroupBy};
use nativeview_query::{EntityId, EntityValue};

use crate::components::collection::{CellContext, CollectionFrame, Phrase, cell};

/// How many fields the second line has room for.
const MORE: usize = 3;

/// The fields of a record that have a place in its line.
#[derive(Clone, PartialEq, Default)]
pub(super) struct Fields {
    /// A box in front, to check the record off.
    pub(super) check: Option<Rc<Field>>,
    /// What the record is called.
    pub(super) title: Option<Rc<Field>>,
    /// The place of the title among all fields that the view shows.
    pub(super) title_at: usize,
    /// What stands at the end of the first line, as an amount.
    pub(super) end: Option<Rc<Field>>,
    /// The second line. The last of several stands at its end.
    pub(super) more: Vec<Rc<Field>>,
    /// The picture on top of a card.
    pub(super) cover: Option<Rc<Field>>,
    /// The round picture beside the title.
    pub(super) avatar: Option<Rc<Field>>,
}

impl Fields {
    /// Gives the fields of the view their places. The caller runs again when they change.
    pub(super) fn of(frame: CollectionFrame) -> Self {
        let is_shared = |field: &Field| {
            let divides = |group: &Group| group.field == field.id && group.by == GroupBy::Value;
            !field.kind.is_many() && frame.table.spec().with(|spec| spec.groups.iter().any(divides))
        };
        // The view names these, also if they are none of the fields that it shows.
        let role = |name: &str| {
            let field = frame.table.spec().with(|spec| spec.layout.roles.get(name).cloned());
            field.and_then(|field| frame.field(&field))
        };
        let mut fields = Self { cover: role("cover"), avatar: role("avatar"), ..Self::default() };
        let mut rest: Vec<(usize, Rc<Field>)> =
            frame.table.fields().iter().enumerate().filter_map(|(at, field)| Some((at, frame.field(field)?))).collect();
        // More boxes would say nothing without their names.
        rest.retain(|(_, field)| {
            let is_box = is_box(frame, field);
            if is_box && fields.check.is_none() {
                fields.check = Some(Rc::clone(field));
            }
            !is_box && fields.cover.as_ref().is_none_or(|cover| cover.id != field.id)
        });
        let mut rest = rest.into_iter();
        (fields.title_at, fields.title) = rest.next().map_or((0, None), |(at, field)| (at, Some(field)));
        // The heading above the record says what its group has in common.
        let is_picture = |field: &Field| fields.avatar.as_ref().is_some_and(|avatar| avatar.id == field.id);
        let rest: Vec<_> = rest.map(|(_, field)| field).filter(|field| !is_shared(field) && !is_picture(field)).collect();
        for field in rest {
            if fields.end.is_none() && cell::is_end_aligned(frame, &field) {
                fields.end = Some(field);
            } else if fields.more.len() < MORE {
                fields.more.push(field);
            }
        }
        fields
    }

    /// Everything in the line as a text for screen readers. The caller runs again when it changes.
    pub(super) fn label(&self, frame: CollectionFrame, record: &EntityId) -> String {
        let mut label = self.name(frame, record);
        for field in self.check.iter().chain(&self.end).chain(&self.more) {
            let text = cell::text(frame, field, &frame.table.value(record, &field.id));
            if !text.is_empty() {
                label.push_str(&format!(", {} {text}", frame.title(field)));
            }
        }
        label
    }

    /// What the record is called. The caller runs again when that changes.
    pub(super) fn name(&self, frame: CollectionFrame, record: &EntityId) -> String {
        let Some(title) = &self.title else {
            return self.check.as_ref().map_or_else(|| frame.say(Phrase::Untitled), |field| frame.title(field));
        };
        let text = cell::text(frame, title, &frame.table.value(record, &title.id));
        if text.is_empty() { frame.say(Phrase::Untitled) } else { text }
    }
}

/// Whether the field is a box that people check, and not something an app shows in its place.
fn is_box(frame: CollectionFrame, field: &Field) -> bool {
    let is_changed = frame.column(&field.id, |column| (column.render.is_some() || column.format.is_some()).then_some(()));
    field.kind == FieldType::Checkbox && is_changed.is_none()
}

/// Whether there is nothing to show of a value. The caller runs again when that changes.
pub(super) fn is_empty(frame: CollectionFrame, cell: &CellContext) -> bool {
    let value = cell.value();
    if frame.column(&cell.field.id, |column| column.render).is_some() {
        return match &value {
            EntityValue::Null => true,
            EntityValue::Text(text) => text.is_empty(),
            EntityValue::List(values) => values.is_empty(),
            _ => false,
        };
    }
    value == EntityValue::Null || cell::text(frame, &cell.field, &value).is_empty()
}
