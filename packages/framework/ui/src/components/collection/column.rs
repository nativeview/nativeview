//! How the fields of a collection are shown: [`Column`] and [`CellContext`].

use std::fmt;
use std::rc::Rc;

use nativeview_collection_view::prelude::{Field, UseTable};
use nativeview_query::{EntityId, EntityValue};
use nativeview_reactive::Callback;
use nativeview_view::AnyView;

/// Turns a value into the text that people read.
pub type ValueFormat = Rc<dyn Fn(&EntityValue) -> String>;

/// How a field is shown, where that should not follow from what it holds.
///
/// ```rust
/// use nativeview_query::EntityValue;
/// use nativeview_ui::prelude::*;
///
/// let amount = Column::new("amount").width(104.0).format(|value| match value {
///     EntityValue::Float(amount) => format!("{amount:.0} €"),
///     _ => String::new(),
/// });
/// assert_eq!(amount.field(), "amount");
/// ```
#[derive(Clone)]
pub struct Column {
    pub(crate) field: String,
    pub(crate) label: Option<String>,
    pub(crate) width: Option<f32>,
    pub(crate) is_end_aligned: Option<bool>,
    pub(crate) format: Option<ValueFormat>,
    pub(crate) render: Option<Callback<CellContext, AnyView>>,
    pub(crate) editor: Option<Callback<CellContext, AnyView>>,
}

impl Column {
    /// Shows the field with this id as its type says.
    #[must_use]
    pub fn new(field: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            label: None,
            width: None,
            is_end_aligned: None,
            format: None,
            render: None,
            editor: None,
        }
    }

    /// Id of the field.
    #[must_use]
    pub fn field(&self) -> &str {
        &self.field
    }

    /// What stands above the column instead of the name of the field.
    #[must_use]
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// How wide the column is in logical pixels until people change it.
    #[must_use]
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// Whether values stand at the end of the line, as numbers do.
    #[must_use]
    pub fn align_end(mut self, is_end_aligned: bool) -> Self {
        self.is_end_aligned = Some(is_end_aligned);
        self
    }

    /// Turns a value into the text that people read. Totals are written the same way.
    #[must_use]
    pub fn format(mut self, format: impl Fn(&EntityValue) -> String + 'static) -> Self {
        self.format = Some(Rc::new(format));
        self
    }

    /// Draws what is in a cell.
    #[must_use]
    pub fn render(mut self, render: impl Into<Callback<CellContext, AnyView>>) -> Self {
        self.render = Some(render.into());
        self
    }

    /// Draws the editor of a cell. It writes with [`CellContext::set`] and ends with [`UseTable::cancel`].
    #[must_use]
    pub fn editor(mut self, editor: impl Into<Callback<CellContext, AnyView>>) -> Self {
        self.editor = Some(editor.into());
        self
    }
}

impl fmt::Debug for Column {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Column").field("field", &self.field).field("width", &self.width).finish_non_exhaustive()
    }
}

/// A cell that an app draws itself, see [`Column::render`].
#[derive(Debug, Clone)]
pub struct CellContext {
    /// The table the cell is in.
    pub table: UseTable,
    /// Id of the record.
    pub record: EntityId,
    /// The field.
    pub field: Rc<Field>,
}

impl CellContext {
    /// What is in the cell. The caller runs again when that changes.
    #[must_use]
    pub fn value(&self) -> EntityValue {
        self.table.value(&self.record, &self.field.id)
    }

    /// Writes a value into the cell. One undo takes it back.
    pub fn set(&self, value: &EntityValue) {
        self.table.set(&self.record, &self.field.id, value);
    }
}
