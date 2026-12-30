//! What a layout shows a collection with: [`CollectionFrame`], and the layouts of an app: [`CollectionLayout`].

use std::borrow::Cow;
use std::fmt;
use std::rc::Rc;

use nativeview_app::{DirectHostHandle, use_direct_host};
use nativeview_collection_view::prelude::{EditOn, Field, UseTable};
use nativeview_query::EntityId;
use nativeview_reactive::{Callback, CopyProp, LocalSignal, Memo, StoredValue, create_effect, untrack};
use nativeview_view::{AnyView, IntoAnyView, Modifier};

use super::{CellContext, CollectionLook, Column, Phrase, Phrases, cell};
use crate::components::interactive::InteractionProps;
use crate::theme::Theme;

/// A way of an app to show a collection, besides those of this library.
///
/// A view shows it if its `layout.kind` is the name of the layout. One that is called `"table"`, `"list"`,
/// `"board"` or `"gallery"` takes the place of that one.
///
/// ```rust
/// use nativeview_ui::prelude::*;
/// use nativeview_view::{IntoAnyView, Text};
///
/// let count = CollectionLayout::new("count", |frame| {
///     Text(move || format!("{} lines", frame.table.lines())).into_any_view()
/// });
/// assert_eq!(count.kind(), "count");
/// ```
#[derive(Clone)]
pub struct CollectionLayout {
    kind: String,
    render: Rc<dyn Fn(CollectionFrame) -> AnyView>,
}

impl CollectionLayout {
    /// A layout with this name.
    #[must_use]
    pub fn new(kind: impl Into<String>, render: impl Fn(CollectionFrame) -> AnyView + 'static) -> Self {
        Self { kind: kind.into(), render: Rc::new(render) }
    }

    /// Its name, which views have in their `layout.kind`.
    #[must_use]
    pub fn kind(&self) -> &str {
        &self.kind
    }

    /// Shows a collection with it.
    #[must_use]
    pub fn render(&self, frame: CollectionFrame) -> AnyView {
        (self.render)(frame)
    }
}

impl fmt::Debug for CollectionLayout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CollectionLayout").field("kind", &self.kind).finish_non_exhaustive()
    }
}

/// What an app says about a collection. These are the props of [`CollectionView`](super::CollectionView).
pub struct CollectionParts {
    /// How fields are shown.
    pub columns: Vec<Column>,
    /// Lines, height of the records, and the footer.
    pub look: Memo<CollectionLook>,
    /// Shows a record on its own.
    pub on_open: Option<Callback<EntityId>>,
    /// What stands there if there are no records.
    pub empty: Option<Callback<(), AnyView>>,
    /// Another language than English.
    pub phrases: Option<Phrases>,
    /// What screen readers call the collection.
    pub label: CopyProp<Option<Cow<'static, str>>>,
    /// What the ids of its nodes begin with.
    pub id: Rc<str>,
}

/// What every layout gets: the table with all that people do in it, and what the app says about it. It is `Copy`.
#[derive(Clone, Copy)]
pub struct CollectionFrame {
    /// The records, the selection and the editor.
    pub table: UseTable,
    /// Lines, height of the records, and the footer.
    pub look: Memo<CollectionLook>,
    pub(crate) on_open: Option<Callback<EntityId>>,
    pub(crate) empty: Option<Callback<(), AnyView>>,
    /// The language and the names that values are written with.
    pub(crate) words: cell::Words,
    /// Whether this is a list or a board, where texts are larger.
    is_list: bool,
    /// Counts how often an editor gave the focus back.
    focus: LocalSignal<u32>,
    /// How many records fit on the screen, for the keys that go a page further. The layout keeps it right.
    pub(crate) page: StoredValue<usize>,
    parts: StoredValue<Parts>,
}

struct Parts {
    columns: Vec<Column>,
    phrases: Option<Phrases>,
    label: CopyProp<Option<Cow<'static, str>>>,
    id: Rc<str>,
    host: DirectHostHandle,
}

impl CollectionFrame {
    /// Puts a table and what the app says about it together, for the component that calls this.
    #[must_use]
    pub fn new(table: UseTable, parts: CollectionParts) -> Self {
        let CollectionParts { columns, look, on_open, empty, phrases, label, id } = parts;
        let frame = Self {
            table,
            look,
            on_open,
            empty,
            words: cell::Words::new(table),
            is_list: false,
            focus: LocalSignal::new(0),
            page: StoredValue::new(10),
            parts: StoredValue::new(Parts { columns, phrases, label, id, host: use_direct_host() }),
        };
        // An edit that others end takes its editor away, and with it the focus.
        let known = untrack(|| table.interruptions());
        let interruptions = Memo::new(move || table.interruptions());
        create_effect(move || {
            if interruptions.get() != known {
                frame.focus();
            }
        });
        frame
    }

    /// The same with texts as large as a list or a board has them.
    pub(crate) const fn for_list(self) -> Self {
        Self { is_list: true, ..self }
    }

    /// Whether this is a list or a board.
    pub(crate) const fn is_list(self) -> bool {
        self.is_list
    }

    /// A cell of a record.
    pub(crate) fn context(self, record: &EntityId, field: &Rc<Field>) -> CellContext {
        let is_end_aligned = cell::is_end_aligned(self, field);
        CellContext { table: self.table, frame: self, record: record.clone(), field: Rc::clone(field), is_end_aligned }
    }

    /// What is in a cell, as the table and the list show it. It follows its value. Empty if there is no such field.
    #[must_use]
    pub fn cell(self, record: &EntityId, field: &str) -> AnyView {
        let Some(field) = self.field(field) else { return ().into_any_view() };
        cell::content(self, self.context(record, &field))
    }

    /// Shows a record on its own, and says whether the app has a way to.
    pub fn open(self, record: &EntityId) -> bool {
        self.on_open.is_some_and(|open| open.try_call(record.clone()).is_some())
    }

    /// Gives the focus back to the collection. An editor does that when it closes, unless people went elsewhere.
    pub(crate) fn focus(self) {
        self.focus.with_mut(|times| *times = times.wrapping_add(1));
    }

    /// Gives the focus back after an editor was closed with a key. In a table that key went to another cell, but in a
    /// list people stay with the record.
    pub(crate) fn edited(self, record: &EntityId) {
        if self.is_list {
            self.table.select_record(record);
        }
        self.focus();
    }

    /// How large the text of a cell is, also while it is edited.
    pub(crate) const fn text_size(self, theme: &Theme) -> f32 {
        if self.is_list { theme.typography.body.size } else { theme.typography.ui.size }
    }

    /// Makes a node the one that gets the focus back, see [`focus`](Self::focus).
    pub(crate) fn takes_focus(self) -> impl Modifier {
        // What was before belonged to another layout, which had the focus or not.
        let known = self.focus.peek();
        InteractionProps::new().focus_times(move || self.focus.get().wrapping_sub(known))
    }

    /// Whether people can edit some of the fields that are shown, in this way. The caller runs again when that changes.
    pub(crate) fn can_edit(self, how: impl Fn(EditOn) -> bool) -> bool {
        let fields = self.table.fields();
        self.table.rules(|rules| fields.iter().any(|field| how(rules.of(field))))
    }

    /// An id below the one of the collection, for example `deals-cell-2-1`.
    #[must_use]
    pub fn id(self, part: fmt::Arguments<'_>) -> String {
        self.parts.with(|parts| format!("{}-{part}", parts.id))
    }

    /// The text for a phrase, in the language of the app. The caller runs again when that changes.
    #[must_use]
    pub fn say(self, phrase: Phrase<'_>) -> String {
        let phrases = self.parts.with(|parts| parts.phrases.clone());
        phrases.and_then(|phrases| phrases.say(&phrase)).unwrap_or_else(|| phrase.to_string())
    }

    /// What screen readers call the collection. The caller runs again when that changes.
    #[must_use]
    pub fn label(self) -> String {
        let label = self.parts.with(|parts| parts.label);
        label.get().map_or_else(|| self.say(Phrase::Collection), Cow::into_owned)
    }

    /// Reaches what the system offers, for example its clipboard.
    pub(crate) fn with_host<R>(self, with: impl FnOnce(&DirectHostHandle) -> R) -> R {
        self.parts.with(|parts| with(&parts.host))
    }

    /// The field with this id.
    #[must_use]
    pub fn field(self, field: &str) -> Option<Rc<Field>> {
        untrack(|| self.table.collection().with(|collection| collection.schema().field(field).cloned().map(Rc::new)))
    }

    /// Reads how a field is shown, or none if that follows from its type.
    pub(crate) fn column<R>(self, field: &str, read: impl FnOnce(&Column) -> Option<R>) -> Option<R> {
        self.parts.with(|parts| read(parts.columns.iter().find(|column| column.field == field)?))
    }

    /// What people read as the name of a field.
    #[must_use]
    pub fn title(self, field: &Field) -> String {
        self.column(&field.id, |column| column.label.clone()).unwrap_or_else(|| field.name.clone())
    }
}

impl fmt::Debug for CollectionFrame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CollectionFrame").finish_non_exhaustive()
    }
}
