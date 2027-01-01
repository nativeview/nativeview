//! Tests of `nativeview-collection-view` through its public API.
#![cfg(test)]

#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::unwrap_used, clippy::panic, reason = "a failure here is a failed test")]

mod clipboard;
mod editing;
mod groups;
mod hooks;
mod moving;
mod nested;
mod selecting;
mod titles;

use std::cell::RefCell;
use std::rc::Rc;
use std::task::Waker;

use nativeview_collection_view::prelude::*;
use nativeview_query::{
    EntityId, EntityRow, EntityStore, EntityValue, FieldMap, FieldOp, FieldPatch, ManualClock, MutationQueue, Shared,
    SnapshotStamp,
};
use nativeview_reactive::{
    LocalSignal, ReactiveRuntime, ScopeId, create_child_scope, create_effect, in_scope, untrack,
};

fn text(text: &str) -> EntityValue {
    EntityValue::Text(text.to_owned())
}

fn deal(title: &str, stage: &str) -> FieldMap {
    FieldMap::from([("title".to_owned(), text(title)), ("stage".to_owned(), text(stage))])
}

/// A place in a group.
fn place_at<'a>(group: &'a [EntityValue], before: Option<&'a EntityId>) -> Place<'a> {
    Place { group, before, ..Place::default() }
}

fn set(field: &str, value: &str) -> FieldPatch {
    FieldPatch::from([(field.to_owned(), FieldOp::Set(text(value)))])
}

fn taken<T>(seen: &Rc<RefCell<Vec<T>>>) -> Vec<T> {
    seen.take()
}

/// A surface with one component.
struct Surface {
    runtime: ReactiveRuntime,
    store: EntityStore,
    component: ScopeId,
}

impl Surface {
    fn new(outbox: MutationQueue) -> Self {
        let runtime = ReactiveRuntime::new();
        let component = runtime.run(|| create_child_scope(ScopeId::ROOT).unwrap());
        Self { runtime, store: EntityStore::with_outbox(Shared::new(ManualClock::new(1_000)), outbox), component }
    }

    fn run<R>(&self, f: impl FnOnce() -> R) -> R {
        self.runtime.run(|| in_scope(self.component, f))
    }

    /// What a surface does for a frame.
    fn frame(&self) {
        while self.runtime.poll_work(Waker::noop()) {
            self.runtime.flush();
        }
        self.runtime.flush();
    }

    /// Runs `read` as a component does, and keeps all that it returned.
    fn watch<T: 'static>(&self, read: impl Fn() -> T + 'static) -> Rc<RefCell<Vec<T>>> {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let all = Rc::clone(&seen);
        self.run(|| create_effect(move || all.borrow_mut().push(read())));
        self.frame();
        seen
    }
}

/// A table on the deals `a` to `e`, in the order of their ids.
struct Sheet {
    surface: Surface,
    spec: LocalSignal<ViewSpec>,
    rules: LocalSignal<Rules>,
    table: UseTable,
}

/// `ann` and `bob` have names, everybody else has none.
struct People;

impl Names for People {
    fn name(&self, _: &str, id: &EntityId) -> Option<String> {
        [("ann", "Ann"), ("bob", "Bob")].iter().find(|(known, _)| *known == id.as_str()).map(|(_, name)| (*name).to_owned())
    }

    fn find(&self, table: &str, name: &str) -> Option<EntityId> {
        ["ann", "bob"].map(EntityId::from).into_iter().find(|id| self.name(table, id).as_deref() == Some(name))
    }

    fn search(&self, _: &str, _: &str, _: usize) -> Vec<(EntityId, String)> {
        Vec::new()
    }
}

impl Sheet {
    fn new(spec: ViewSpec) -> Self {
        Self::nested(spec, &[])
    }

    /// People can set the order of the deals.
    fn by_hand(spec: ViewSpec) -> Self {
        Self::of(spec, &[], vec![Field::new("place", FieldType::Rank)])
    }

    /// Some of the deals are `above` others: `(b, a)` puts `b` below `a`.
    fn nested(spec: ViewSpec, above: &[(&str, &str)]) -> Self {
        Self::of(spec, above, Vec::new())
    }

    fn of(spec: ViewSpec, above: &[(&str, &str)], more: Vec<Field>) -> Self {
        let surface = Surface::new(MutationQueue::with_client_id(1));
        let rows = [("a", "lead", 10), ("b", "lead", 20), ("c", "won", 30), ("d", "won", 40), ("e", "lead", 50)];
        let rows = rows.map(|(id, stage, amount)| {
            let mut fields = deal(&id.to_uppercase(), stage);
            fields.insert("amount".to_owned(), EntityValue::Float(f64::from(amount)));
            if let Some((_, above)) = above.iter().find(|(below, _)| *below == id) {
                fields.insert("above".to_owned(), EntityValue::Ref((*above).into()));
            }
            EntityRow::new(id, fields, 1)
        });
        surface.store.apply_table_snapshot("deals", rows, SnapshotStamp::new(1, 1), true);
        let mut fields = vec![
            Field::new("title", FieldType::Text),
            Field::new("stage", FieldType::choice(["lead", "won"])),
            Field::new("amount", FieldType::Number),
            Field::new("done", FieldType::Checkbox),
            Field::new("tags", FieldType::choices(["hot", "big"])),
            Field::new("owner", FieldType::reference("people")),
            Field::new("above", FieldType::reference("deals")),
            Field::new("due", FieldType::Date),
        ];
        fields.extend(more);
        let schema = Schema::new("deals", fields);
        let (spec, rules, table) = surface.run(|| {
            let spec = LocalSignal::new(spec);
            let rules = LocalSignal::new(Rules { names: Rc::new(People), ..Rules::default() });
            let deals = use_collection(&surface.store, schema.unwrap(), Environment::default);
            (spec, rules, deals.use_table(spec, move || rules.get()))
        });
        surface.frame();
        Self { surface, spec, rules, table }
    }

    /// Titles, stages and amounts in the order of the ids.
    fn plain() -> Self {
        Self::new(seeing(&["title", "stage", "amount"]))
    }

    fn act<R>(&self, act: impl FnOnce(UseTable) -> R) -> R {
        let result = self.surface.run(|| act(self.table));
        self.surface.frame();
        result
    }

    /// Clicks on a cell.
    fn click(&self, record: usize, field: usize) {
        assert_eq!(self.act(|table| table.press(CellAt { record, field }, 1, false)), Outcome::Done);
    }

    /// Clicks on a cell and drags to another.
    fn drag(&self, from: (usize, usize), to: (usize, usize)) {
        self.click(from.0, from.1);
        self.act(|table| table.extend(CellAt { record: to.0, field: to.1 }));
    }

    /// Presses a key, for example `Shift+Tab` or `Mod+c`.
    fn press(&self, key: &str) -> Outcome {
        let (held, name) = key.rsplit_once('+').filter(|(held, _)| !held.is_empty()).unwrap_or(("", key));
        let (shift, primary, other) = (held.contains("Shift"), held.contains("Mod"), held.contains("Alt"));
        let key = Key { name, shift, primary, other };
        self.act(|table| table.run(key.command(3, false).unwrap()))
    }

    /// Types a text into the open editor.
    fn enter(&self, text: &str) {
        self.act(|table| {
            assert!(table.editing().is_some(), "nothing is edited");
            table.type_text(text.to_owned());
        });
    }

    fn paste(&self, rows: &[&[&str]]) {
        self.act(|table| table.paste(cells(rows)));
    }

    /// The lines: `lead (3) | A lead 10 | ..`.
    fn lines(&self) -> String {
        self.act(|table| untrack(|| {
            let value = |record: &EntityId, field: &String| match table.value(record, field) {
                EntityValue::Text(text) => text,
                EntityValue::Float(number) => number.to_string(),
                EntityValue::Bool(value) => value.to_string(),
                EntityValue::Ref(id) => id.as_str().to_owned(),
                EntityValue::List(values) => format!("{}", values.len()),
                _ => "-".to_owned(),
            };
            let line = |at| table.line(at, |shown, line| match line {
                Line::Heading { group, .. } => {
                    let name = group.value().as_str().unwrap_or("none").to_owned();
                    format!("{name} ({})", group.len())
                }
                Line::Record { id, .. } => {
                    shown.fields.iter().map(|field| value(id, field)).collect::<Vec<_>>().join(" ")
                }
            });
            (0..table.lines()).map(|at| line(at).unwrap()).collect::<Vec<_>>().join(" | ")
        }))
    }

    /// The titles of the selected records, and the selected fields: `C.amount [B C] [amount done]`.
    fn selected(&self) -> String {
        self.act(|table| untrack(|| {
            let title = |record: &EntityId| table.value(record, "title").as_str().unwrap_or("-").to_owned();
            table.selection(|selection| {
                let Some((record, field)) = selection.current() else { return "nothing".to_owned() };
                let cursor = format!("{}.{field}", title(record));
                if !selection.is_range() {
                    return cursor;
                }
                let (records, fields) = table.read(|shown| {
                    let (records, fields) = selection.cells(shown);
                    (records, fields.to_vec())
                }).unwrap();
                let records: Vec<String> = records.iter().map(title).collect();
                format!("{cursor} [{}] [{}]", records.join(" "), fields.join(" "))
            })
        }))
    }

    /// The text in the editor, with `!` if the cell cannot hold it.
    fn editor(&self) -> Option<String> {
        let editing = self.act(UseTable::editing)?;
        Some(format!("{}{}", editing.text, if editing.is_refused { "!" } else { "" }))
    }

    fn problem(&self) -> Option<Problem> {
        self.act(UseTable::problem)
    }

    fn undo(&self) {
        assert_eq!(self.press("Mod+z"), Outcome::Done);
    }
}

fn cells(rows: &[&[&str]]) -> Vec<Vec<String>> {
    rows.iter().map(|row| row.iter().map(|cell| (*cell).to_owned()).collect()).collect()
}

fn seeing(fields: &[&str]) -> ViewSpec {
    ViewSpec { fields: fields.iter().map(|id| (*id).to_owned()).collect(), ..ViewSpec::default() }
}

fn by_stage() -> ViewSpec {
    ViewSpec { groups: vec![Group::new("stage")], ..seeing(&["title", "amount"]) }
}

fn sorted(field: &str) -> ViewSpec {
    ViewSpec { sort: vec![Sort::ascending(field)], ..seeing(&["title", "stage", "amount"]) }
}
