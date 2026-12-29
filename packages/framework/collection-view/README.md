<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-collection-view`

[![crates.io](https://img.shields.io/crates/v/nativeview-collection-view.svg)](https://crates.io/crates/nativeview-collection-view)
[![docs.rs](https://docs.rs/nativeview-collection-view/badge.svg)](https://docs.rs/nativeview-collection-view)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-collection-view) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/collection-view)

A [`Collection`](https://docs.rs/nativeview-collection-view/latest/nativeview_collection_view/?search=Collection) in an app: it follows a table of the store, and components that read it run again when what they
read changes.

```rust
use nativeview_collection_view::prelude::*;
use nativeview_query::{EntityStore, EntityValue, FieldMap, ManualClock, Shared};
use nativeview_reactive::ReactiveRuntime;

let schema = Schema::new("deals", vec![
    Field::new("stage", FieldType::choice(["lead", "won"])),
    Field::new("amount", FieldType::Number),
])?;
let deals = use_collection(&store, schema, Environment::default);
let board = deals.use_view(|| ViewSpec { groups: vec![Group::new("stage")], ..ViewSpec::default() });

let ids = deals.insert([FieldMap::from([("stage".to_owned(), EntityValue::Text("lead".to_owned()))])])?;
let lead = [EntityValue::Text("lead".to_owned())];
assert_eq!(board.read(|view| view.group(&lead).unwrap().len()), Some(1));

// Dropping the card in another column writes the field that puts it there.
let won = [EntityValue::Text("won".to_owned())];
let card = Moved { record: ids[0].clone(), from: lead.to_vec() };
board.place(&[card], Place { group: &won, ..Place::default() })?;
assert_eq!(board.read(|view| view.group(&won).unwrap().len()), Some(1));

deals.undo()?;
assert_eq!(board.read(|view| view.group(&lead).unwrap().len()), Some(1));
```

[`UseCollection::use_table`](https://docs.rs/nativeview-collection-view/latest/nativeview_collection_view/?search=UseCollection%3A%3Ause_table) adds what a table needs that people work in: a cursor, a selection, an editor, copy and
paste.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
