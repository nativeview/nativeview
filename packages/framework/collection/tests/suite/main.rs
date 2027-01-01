//! Tests of `nativeview-collection` through its public API.
#![cfg(test)]

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failure here is a failed test")]

mod arrange;
mod cells;
mod engine;
mod environment;
mod formulas;
mod near;
mod nested;
mod oracle;
mod outline;
mod places;
mod random;
mod renamed;
mod selection;
mod store;
mod stepping;
mod stored;

use std::collections::BTreeMap;

use nativeview_collection::{Collection, Environment, Field, FieldType, Place, Schema};
use nativeview_query::{EntityId, EntityValue, FieldMap};

type Table = BTreeMap<EntityId, FieldMap>;

fn text(text: &str) -> EntityValue {
    EntityValue::Text(text.to_owned())
}

fn reference(id: &str) -> EntityValue {
    EntityValue::Ref(EntityId::from(id))
}

fn fields<const N: usize>(fields: [(&str, EntityValue); N]) -> FieldMap {
    fields.into_iter().map(|(id, value)| (id.to_owned(), value)).collect()
}

/// A place in a group.
fn place_at<'a>(group: &'a [EntityValue], before: Option<&'a EntityId>) -> Place<'a> {
    Place { group, before, ..Place::default() }
}

/// A field of every kind.
fn schema() -> Schema {
    Schema::new(
        "deals",
        vec![
            Field::new("title", FieldType::Text),
            Field::new("stage", FieldType::choice(["lead", "talk", "offer", "won", "lost"])),
            Field::new("tags", FieldType::choices(["hot", "big", "old", "new"])),
            Field::new("owner", FieldType::reference("people")),
            Field::new("watchers", FieldType::references("people")),
            Field::new("amount", FieldType::Number),
            Field::new("seats", FieldType::Integer),
            Field::new("done", FieldType::Checkbox),
            Field::new("due", FieldType::Date),
            Field::new("made", FieldType::DateTime),
            Field::new("place", FieldType::Rank),
            Field::new("account", FieldType::reference("companies")),
            Field::new("shelf", FieldType::Rank),
            Field::new("above", FieldType::reference("deals")),
        ],
    )
    .unwrap()
}

fn collection(table: &Table, environment: Environment) -> Collection {
    collection_of(schema(), table, environment)
}

fn collection_of(schema: Schema, table: &Table, environment: Environment) -> Collection {
    let mut collection = Collection::new(schema, environment);
    collection.apply(table.iter().map(|(id, fields)| (id, Some(fields))));
    collection
}
