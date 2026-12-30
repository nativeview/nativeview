# Collections: One Engine Behind Tables, Boards, Calendars & Charts

> **Status:** Slices 1 to 3 are built, the rest is proposed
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

### 3.7 Records below others are one list

`ViewSpec::nest` names a field that refers to one record of the same table, and every record stands below the one it refers to.

- **One list, not a tree.** Every record is followed by all that is below it. So that is next to each other, moves as one piece, and is found by halving. Selection, copy, paste, fill and virtualized lists work on lines as they did before. An edit costs as much as what it moves.
- **What is not there is no obstacle.** A record whose reference leads nowhere stands at the top, and goes below the other one when that arrives.
- **Circles are cut, not repaired.** Two people can put two records below each other at the same moment, and the store takes both edits. The record with the smallest id in the circle stands at the top then. That depends on nothing but the records, so everybody sees the same, and nothing is written that nobody asked for. A move that would close a circle is refused (`PlaceError::Circle`).
- **A filter keeps the way up.** What is above a match is shown even if the filter leaves it out, because a sub-task says little without its task. It is marked (`ViewRef::is_match`), and counts in no total. What is below a match has to match by itself: who filters for open tasks does not want the closed sub-tasks. [Notion](https://www.notion.com/help/tasks-and-dependencies) calls this "parents and sub-items".
- **The record at the top decides on the group.** Otherwise a sub-task in another stage would be torn from its task. A group counts all records in it that match, on every level.
- **Deleting a record deletes what is below it**, also what is closed or filtered out, as in Notion. It is one step, so one undo brings all of it back. Moving the sub-tasks to the top instead would leave them without what they belong to, among the records of everybody else.
- **A new record below another** gets the reference and what the filter asks for, but not the values of the group, because they do not decide where it stands.
- **What is closed is not part of the view.** `Outline` knows it, for groups and records alike, so one person closing a task does not close it for others.
- **Keys:** the arrows alone always go to another cell, as the [ARIA treegrid pattern](https://www.w3.org/WAI/ARIA/apg/patterns/treegrid/) has it for cells with the focus. Alt with left and right closes and opens, for records and groups alike. With Shift too, records go a level up or down, as rows do in Excel when they are grouped.

### 3.8 A board is lists next to each other

- **A stage is a part of the list.** The list draws a range of lines of the outline. The list layout gives it all of them, and a board one list per outermost group. So cards have the same fields, groups inside a stage, editors and new records as the lines of the list, and nothing had to be written twice.
- **Only the cards have a surface.** The stages have no boxes around them unless an app wants them (`CollectionLook::has_boxes`). A heading says how many cards there are and what they add up to, for every total of the view.
- **A hidden stage is a closed group.** It waits in a tray at the end, and cards can be dropped on it there. The same group is closed in the table and the list, so there is no setting that only boards have.
- **One Tab stop.** For screen readers the board is a tree: stages, and cards below them. Left and right go to the next stage and stay at the same height. What people do by dragging is also in the menu of a card and has keys.
- **On a narrow screen one stage at a time.** The names of all stages are above it. The line below them follows the finger. A card is held and dropped on a name, and a name that people wait on shows its stage, so that they can put the card between others.
- **The card in the hand stays mounted.** Stages and cards are virtualized. The node that has the pointer keeps its place in the list while it is scrolled away (`VirtualListController::keep`), because a pointer whose node is gone is lost on every platform.
- **Where a card can go follows from the view.** Without `sort` and with a `Rank` field it goes between two others, and a line shows where. With a sort order the whole stage lights up, because the order decides on the place.

## 4. Slices

1. **Engine** (`nativeview-collection`) — built. Schema, filters, sort, groups, totals, saved views, places, new records.
2. **Grid** (`nativeview-collection-view`, `CollectionView` in `nativeview-ui`) — built. `use_collection` over `EntityStore`, an outline of groups and rows, copy, paste and fill as one undoable step, records below others (3.7), a cell and an editor per field kind, the table and the list. Replaced `DataGrid`.
   - The default look is quiet: hairlines between rows, no lines between columns. Lines like in a sheet are an option, as is the height of the rows.
   - Table and list are two layouts of the same view, and both work on every platform. Only the default differs: a list on phones, a table elsewhere.
   - One click selects. A double-click, Enter or typing edits. Apps can change what starts an edit, for the grid or for a field, and turn editing off.
3. **Board, gallery** — on `nativeview_primitives::dnd`, virtualized. Built: the board (3.8) replaced `StageBoard`, the gallery is a list with several columns, and the page of a record is the table on its side. The small CRM in `examples/demos/src/demos/crm/` is the test that it is enough.
4. **Controls** — filter, sort, group and field menus, saved views with personal changes, state in the URL. One facet engine instead of two; `FilterBar` reads and writes `Formula`. CSV export. Replaces `DataTable`, which has all of these today.
5. **Relations, rollups, formulas** — `Formula` over referred records, computed fields, sorting references by title, and its text form.
6. **Calendar and timeline** — `Schedule` over a collection.
7. **Many people, many records** — cursors and selections of others, permissions, and views computed on the server for tables that do not fit on a device.
8. **Charts, pivot, forms** — `ChartSpec` from groups and totals, forms from a schema.
9. **Sheets** and `.xlsx`.

Every slice deletes what it replaces, works on every host, and starts with mockups where people see something new.
