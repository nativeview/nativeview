//! How people arrange the columns of a view: which ones, in which order, how wide, and by which the records are sorted.

use nativeview_query::EntityValue;

use crate::schema::{FieldType, Schema};
use crate::view::{Layout, Order, Sort, ViewSpec};

const WIDTH: &str = "width:";

impl ViewSpec {
    /// The fields people see, in order: those the view names, or all if it names none.
    ///
    /// Fields that are gone from the schema are left out, and so is the order people set by hand.
    pub fn shown_fields<'a>(&'a self, schema: &'a Schema) -> impl Iterator<Item = &'a String> {
        let is_seen = |id: &String| schema.field(id).is_some_and(|field| field.kind != FieldType::Rank);
        let all = if self.fields.iter().any(is_seen) { &[] } else { schema.fields() };
        let is_first = |at: usize, id: &String| !self.fields[..at].contains(id);
        let named = self.fields.iter().enumerate().filter(move |(at, id)| is_first(*at, id)).map(|(_, id)| id);
        named.chain(all.iter().map(|field| &field.id)).filter(move |id| is_seen(id))
    }

    /// Hides a field, and says whether that is something new. The last one stays, because nobody could get the others
    /// back from a table without columns.
    pub fn hide(&mut self, schema: &Schema, field: &str) -> bool {
        let mut shown: Vec<String> = self.shown_fields(schema).cloned().collect();
        let Some(at) = shown.iter().position(|id| id == field).filter(|_| shown.len() > 1) else {
            return false;
        };
        shown.remove(at);
        self.fields = shown;
        true
    }

    /// Shows a field in front of the one at `to`, or behind all others, and says whether that is something new.
    ///
    /// A field people see already is moved there. `to` is its place among the others.
    pub fn show(&mut self, schema: &Schema, field: &str, to: usize) -> bool {
        let mut fields: Vec<String> = self.shown_fields(schema).filter(|id| *id != field).cloned().collect();
        fields.insert(to.min(fields.len()), field.to_owned());
        let after = Self { fields, ..Self::default() };
        if after.shown_fields(schema).eq(self.shown_fields(schema)) {
            return false;
        }
        self.fields = after.shown_fields(schema).cloned().collect();
        true
    }

    /// Which way the view is sorted by a field, and how many others count more.
    #[must_use]
    pub fn order_of(&self, field: &str) -> Option<(usize, Order)> {
        self.sort.iter().enumerate().find(|(_, sort)| sort.field == field).map(|(at, sort)| (at, sort.order))
    }

    /// Sorts by a field, then the other way round, then not any more: what a click on a column does.
    ///
    /// With `also`, the other fields that the view is sorted by still count, and more than this one.
    pub fn sort_next(&mut self, field: &str, also: bool) {
        let next = match self.order_of(field) {
            None => Some(Order::Ascending),
            Some((_, Order::Ascending)) => Some(Order::Descending),
            Some((_, Order::Descending)) => None,
        };
        self.sort_by(field, next, also);
    }

    /// Sorts by a field, or not. With `also`, the other fields that the view is sorted by still count.
    pub fn sort_by(&mut self, field: &str, order: Option<Order>, also: bool) {
        let at = self.order_of(field).map(|(at, _)| at).filter(|_| also);
        if !also {
            self.sort.clear();
        }
        match (at, order) {
            (Some(at), Some(order)) => self.sort[at].order = order,
            (Some(at), None) => drop(self.sort.remove(at)),
            (None, Some(order)) => self.sort.push(Sort { field: field.to_owned(), order }),
            (None, None) => {}
        }
    }
}

impl Layout {
    /// How wide people made the column of a field, in logical pixels.
    #[must_use]
    pub fn width(&self, field: &str) -> Option<f32> {
        match self.options.get(&format!("{WIDTH}{field}"))? {
            EntityValue::Int(width) if *width > 0 => Some(*width as f32),
            _ => None,
        }
    }

    /// Makes the column of a field as wide as this, or as wide as it was at first. Says whether that is something new.
    pub fn set_width(&mut self, field: &str, width: Option<f32>) -> bool {
        let width = width.filter(|width| width.is_finite()).map(|width| width.round().max(1.0));
        if self.width(field) == width {
            return false;
        }
        let key = format!("{WIDTH}{field}");
        match width {
            Some(width) => self.options.insert(key, EntityValue::Int(width as i64)),
            None => self.options.remove(&key),
        };
        true
    }
}
