<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-collection`

[![crates.io](https://img.shields.io/crates/v/nativeview-collection.svg)](https://crates.io/crates/nativeview-collection)
[![docs.rs](https://docs.rs/nativeview-collection/badge.svg)](https://docs.rs/nativeview-collection)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-collection) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/collection)

Headless collections: what is behind a table, a board, a calendar and a chart of the same records.

A view puts records in places. What a person does in it — dropping a card in another column, an appointment on
another day, a row between two others — changes the fields that define the place. This crate is both directions,
without anything that draws:

- [`Schema`](https://docs.rs/nativeview-collection/latest/nativeview_collection/?search=Schema) says what the fields of the records hold. Their kind decides how values compare, group and add up.
- [`ViewSpec`](https://docs.rs/nativeview-collection/latest/nativeview_collection/?search=ViewSpec) says which records a view shows, in which order, divided into which groups, and with which totals. It
  is plain data. [`View`](https://docs.rs/nativeview-collection/latest/nativeview_collection/?search=View) stores it as a record, so views are synced, shared and undone like everything else.
- [`Formula`](https://docs.rs/nativeview-collection/latest/nativeview_collection/?search=Formula) is the language of filters.
- [`Collection`](https://docs.rs/nativeview-collection/latest/nativeview_collection/?search=Collection) keeps any number of views up to date, edit by edit.
- [`Collection::place`](https://docs.rs/nativeview-collection/latest/nativeview_collection/?search=Collection%3A%3Aplace) says what to write so that records are in another place, and [`Collection::fields_at`](https://docs.rs/nativeview-collection/latest/nativeview_collection/?search=Collection%3A%3Afields_at) what a
  new record needs to be there.
- [`ViewSpec::nest`](https://docs.rs/nativeview-collection/latest/nativeview_collection/?search=ViewSpec%3A%3Anest) shows records below others, as a task and what it is made of. [`Collection::indent`](https://docs.rs/nativeview-collection/latest/nativeview_collection/?search=Collection%3A%3Aindent) and
  [`outdent`](https://docs.rs/nativeview-collection/latest/nativeview_collection/?search=Collection%3A%3Aoutdent) move them a level down or up.
- [`Collection::copy`](https://docs.rs/nativeview-collection/latest/nativeview_collection/?search=Collection%3A%3Acopy), [`paste`](https://docs.rs/nativeview-collection/latest/nativeview_collection/?search=Collection%3A%3Apaste), [`clear`](https://docs.rs/nativeview-collection/latest/nativeview_collection/?search=Collection%3A%3Aclear) and [`extend`](https://docs.rs/nativeview-collection/latest/nativeview_collection/?search=Collection%3A%3Aextend)
  work on [`Cells`](https://docs.rs/nativeview-collection/latest/nativeview_collection/?search=Cells) next to each other, as in a spreadsheet.
- [`Outline`](https://docs.rs/nativeview-collection/latest/nativeview_collection/?search=Outline) is a view as lines from top to bottom, for everything that scrolls.
- [`Selection`](https://docs.rs/nativeview-collection/latest/nativeview_collection/?search=Selection) is where a person is in a table and which cells they mean, and [`Key::command`](https://docs.rs/nativeview-collection/latest/nativeview_collection/?search=Key%3A%3Acommand) what a key does.

The records stay where they are, for example in the `EntityStore` of `nativeview-query`. Changes come in as the
fields a record has now, and go out as the `FieldPatch` that its outbox, its undo and its conflict rules work with.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
