# Collections: One Engine Behind Tables, Boards, Calendars & Charts

> **Status:** Slice 1 and what slice 2 needs besides drawing are built, the rest is proposed
> **Scope:** `packages/framework/collection` (new), `packages/framework/collection-view`, then `packages/framework/ui`, `packages/modules/charts`, `examples/`
> **Backlog:** Collections

---

## 1. Problem

Spreadsheets, Notion, Airtable and every CRM show the same records in different ways. NativeView has a widget for most of those ways, but each has a data model of its own:

| Widget | Its records | Its edits |
| :-- | :-- | :-- |
| `DataTable` | rows by index, cells from a callback | a `String` |
| `DataGrid` | rows by index | none |
| `StageBoard` | `StageCard { title, subtitle, badge }` | none, no drag and drop |
| `Schedule` | `ScheduleEvent` | its own drag session |
| `FilterBar` | none, it produces text tokens | – |

The store that apps keep their records in (`EntityStore` in `nativeview-query`) has typed values, optimistic patches, an outbox, conflict rules and undo. No widget reads from it or writes to it. There are two facet engines, two `CellCoord`, and no field types, totals, formulas or full saved views.

## 2. The idea

**A view puts records in places. Moving a record to another place writes the fields that define that place.**

Both directions belong together, so no layout needs code for what a drop means:

| Layout | A place is | A drop or an edit writes |
| :-- | :-- | :-- |
| Grid | record × field | that field |
| Board, swimlanes | a value per division, and a rank | those fields, and the rank |
| Calendar, timeline | a span of days | start and end |
| Tree | a parent, and a rank | the parent, and the rank |
| Chart, pivot | a total | nothing, it leads to the records behind it |

A CRM pipeline needs no concept of its own. An entry in it is a record of a second collection that refers to a person or company and has a stage.

## 3. Decisions

### 3.1 One engine, thin layouts

| | One engine, thin layouts | Connect each widget to the store | A SQL engine in the client |
| :-- | :-- | :-- | :-- |
| Filter, group, drag, edit | once | once per widget | filter and group once, the rest per widget |
| A new layout | draws | starts from nothing | starts from the queries |
| Cost | the engine comes first, widgets are rebuilt on it | fastest first result | a large download, and a second copy of the records |

### 3.2 Four parts, and what an app can replace

- **Model:** `Schema` and its `FieldType`s say how values compare, group and add up. `Formula` is one language for filters now, and for formulas, rollups, validation and conditional formatting later. The records stay in the store.
- **Controller:** `ViewSpec` says what a view shows. `Collection` keeps open views up to date, `Collection::place` turns a drop into changes.
- **View:** a layout draws groups and records and calls `place`.
- An app can restyle a layout, replace a cell or card, add a layout under a name of its own (`Layout::kind`), or use the engine alone.

### 3.3 A view is a record

`View` implements `EntityRecord`. Views are synced, shared, undone and protected as any record. Every setting is a field, so two people can change the sort and the filter at once. What one person changes for themselves is a `FieldPatch` over the shared view, until they make it the default for everybody.

A filter is stored as a list that starts with its operator: `["and", [">", ["field", "amount"], 2500], ["=", ["field", "owner"], ["me"]]]`. A view with an operator this version does not know is not shown, because another selection than the saved one would be worse than none.

### 3.4 Typed columns, kept up to date edit by edit

The engine holds a column for each field that an open view filters, sorts, groups or adds up by, and nothing else. A batch of edits takes the changed rows out while the old values are still there and puts them in again with the new ones ([DBSP](https://docs.feldera.com/vldb23.pdf) shows that such steps compose). The first load is the same step with nothing before it, so there is one path to test.

- **Totals** are exact: `ExactSum` is a fixed-point number wide enough for every `f64`. A plain sum drifts when values come and go, and two people would read different totals for the same records.
- **Texts** sort by `nativeview_i18n::sort_key`, which is worked out once per text. Comparing through the system collation took 2 s for 100,000 records, and its order differs between platforms.
- **Records in several groups** (several tags) count once in what contains them.
- **Time**: `today`, the time zone, the first day of the week and the person looking are in `Environment`. Views that do not depend on what changed are not computed again.

### 3.5 Cells go through the store, rooms are for presence and rich text

A CRDT room holds 65,536 slots by default. One slot per cell would be about 6,500 records with 10 fields. The store orders edits on the server and resolves conflicts per field, which is what a cell needs. Rooms (`nativeview-sync`) carry who is where, and rich text inside a record.

The order people set by hand is a field (`FieldType::Rank`) with a fraction written as text. Moving a record writes one field. A list that deletes and inserts [can show a record twice](https://martin.kleppmann.com/papers/list-move-papoc20.pdf) if two people move it at once.

### 3.6 Free-form sheets are another source, later

A formula per column fits this model. In a spreadsheet every cell can have a formula of its own that points at other cells, which needs a graph of cells. Sheets can share `Formula`, the grid and the totals, but come last.

## 4. Slices

1. **Engine** (`nativeview-collection`) — built. Schema, filters, sort, groups, totals, saved views, places, new records.
2. **Grid** — `use_collection` over `EntityStore`, an outline of groups and rows, copy, paste and fill as one undoable step, and `use_table`, which does everything a table does except drawing, are built. Next: a cell and an editor per field kind on `VirtualGrid2D`, and the list. Replaces `DataGrid` and `DataTable`; keeps their selection, column, editing and CSV engines.
   - The default look is quiet: hairlines between rows, no lines between columns. Lines like in a sheet are an option, as is the height of the rows.
   - Table and list are two layouts of the same view, and both work on every platform. Only the default differs: a list on phones, a table elsewhere.
   - One click selects. A double-click, Enter or typing edits. Apps can change what starts an edit, for the grid or for a field, and turn editing off.
3. **Board, list, gallery** — on `nativeview_primitives::dnd`, virtualized. Replaces `StageBoard`. A small CRM in `examples/` is the test that it is enough.
4. **Controls** — filter, sort, group and field menus, saved views with personal changes, state in the URL. One facet engine instead of two; `FilterBar` reads and writes `Formula`.
5. **Relations, rollups, formulas** — `Formula` over referred records, computed fields, sorting references by title, and its text form.
6. **Calendar and timeline** — `Schedule` over a collection.
7. **Many people, many records** — cursors and selections of others, permissions, and views computed on the server for tables that do not fit on a device.
8. **Charts, pivot, forms** — `ChartSpec` from groups and totals, forms from a schema.
9. **Sheets** and `.xlsx`.

Every slice deletes what it replaces, works on every host, and starts with mockups where people see something new.
