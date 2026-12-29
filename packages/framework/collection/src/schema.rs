//! What the records of a collection hold: [`Schema`], [`Field`] and [`FieldType`].

use std::collections::BTreeSet;
use std::fmt;

use nativeview_query::EntityValue;

use crate::column::id_in;

/// The fields of one collection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schema {
    table: String,
    fields: Vec<Field>,
}

/// One field of a record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// Name of the value in a record. It stays when the field is renamed.
    pub id: String,
    /// What people read.
    pub name: String,
    /// What the field holds.
    pub kind: FieldType,
}

/// What a field holds, and with it how its values compare, group and add up.
///
/// A value that does not fit the kind counts as empty. It is never an error, because the records of a collection
/// are written by many clients and outlive changes of the schema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldType {
    /// `EntityValue::Text`. Compares without regard to case and accents.
    Text,
    /// Stored as `EntityValue::Float`. Calculates with `f64`.
    Number,
    /// A whole number, stored as `EntityValue::Int`. Calculates with `f64`, so it is exact up to 2^53.
    Integer,
    /// `EntityValue::Bool`. A missing value is unchecked.
    Checkbox,
    /// A day without a time: `EntityValue::Int`, days since 1970-01-01.
    Date,
    /// A point in time: `EntityValue::Int`, milliseconds since 1970-01-01 UTC.
    DateTime,
    /// One or several of a fixed set of options, by id: `EntityValue::Text`, or a `List` of them.
    Choice {
        /// The options in the order they sort and group in.
        options: Vec<ChoiceOption>,
        /// Whether a record can have several.
        many: bool,
    },
    /// One or several records of a table: `EntityValue::Ref`, or a `List` of them.
    Reference {
        /// Table of the records referred to.
        table: String,
        /// Whether a record can refer to several.
        many: bool,
    },
    /// The place of a record in an order people set by hand, as [`rank_between`](crate::rank_between) makes them.
    Rank,
}

/// One option of a [`FieldType::Choice`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChoiceOption {
    /// The stored value. It stays when the option is renamed.
    pub id: String,
    /// What people read.
    pub name: String,
    /// The colour people know it by.
    pub tint: Tint,
}

/// The colour of an option.
///
/// It is a hue and not a finished colour, so that it can be read in light, dark and high contrast.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Tint {
    /// One that follows from the place of the option, so that neighbours differ.
    #[default]
    Auto,
    /// Grey, for what needs no attention.
    Gray,
    /// An angle on the colour wheel: 25 is red, 75 amber, 150 green, 260 blue.
    Hue(u16),
}

/// Why a [`Schema`] cannot be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchemaError {
    /// A field has no id.
    FieldWithoutId,
    /// Two fields have the same id.
    DuplicateField(String),
    /// A choice has two options with the same id, or one without an id.
    InvalidOptions(String),
}

impl fmt::Display for SchemaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FieldWithoutId => f.write_str("a field has no id"),
            Self::DuplicateField(id) => write!(f, "two fields have the id `{id}`"),
            Self::InvalidOptions(id) => {
                write!(f, "the options of `{id}` need ids that differ and are not empty")
            }
        }
    }
}

impl std::error::Error for SchemaError {}

impl Field {
    /// A field that people see under its id until they name it.
    pub fn new(id: impl Into<String>, kind: FieldType) -> Self {
        let id = id.into();
        Self {
            name: id.clone(),
            id,
            kind,
        }
    }

    /// The same field under another name.
    #[must_use]
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }
}

impl FieldType {
    /// A choice of one option. An option that is only an id is read as that.
    pub fn choice<O: Into<ChoiceOption>>(options: impl IntoIterator<Item = O>) -> Self {
        Self::Choice {
            options: options.into_iter().map(Into::into).collect(),
            many: false,
        }
    }

    /// A choice of several options.
    pub fn choices<O: Into<ChoiceOption>>(options: impl IntoIterator<Item = O>) -> Self {
        Self::Choice {
            options: options.into_iter().map(Into::into).collect(),
            many: true,
        }
    }

    /// A reference to one record of `table`.
    pub fn reference(table: impl Into<String>) -> Self {
        Self::Reference {
            table: table.into(),
            many: false,
        }
    }

    /// References to several records of `table`.
    pub fn references(table: impl Into<String>) -> Self {
        Self::Reference {
            table: table.into(),
            many: true,
        }
    }

    /// The options or records that a value stands for, in its order. What the field cannot hold is none of them.
    pub fn ids<'a>(&'a self, value: &'a EntityValue) -> impl Iterator<Item = &'a EntityValue> {
        let values = match value {
            EntityValue::List(values) if self.is_many() => values.as_slice(),
            value => std::slice::from_ref(value),
        };
        values.iter().filter(|value| id_in(self, value).is_some())
    }

    /// Whether a record can have several values in this field.
    #[must_use]
    pub const fn is_many(&self) -> bool {
        matches!(
            self,
            Self::Choice { many: true, .. } | Self::Reference { many: true, .. }
        )
    }
}

impl ChoiceOption {
    /// An option that people see under its id until they name it.
    pub fn new(id: impl Into<String>) -> Self {
        let id = id.into();
        Self {
            name: id.clone(),
            id,
            tint: Tint::Auto,
        }
    }

    /// The same option under another name.
    #[must_use]
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    /// The same option in another colour.
    #[must_use]
    pub const fn tinted(mut self, tint: Tint) -> Self {
        self.tint = tint;
        self
    }
}

impl From<&str> for ChoiceOption {
    fn from(id: &str) -> Self {
        Self::new(id)
    }
}

impl Schema {
    /// The schema of `table`.
    ///
    /// # Errors
    ///
    /// If the ids of the fields, or of the options of one of them, are empty or not unique.
    pub fn new(table: impl Into<String>, fields: Vec<Field>) -> Result<Self, SchemaError> {
        let mut seen = BTreeSet::new();
        for field in &fields {
            if field.id.is_empty() {
                return Err(SchemaError::FieldWithoutId);
            }
            if !seen.insert(field.id.as_str()) {
                return Err(SchemaError::DuplicateField(field.id.clone()));
            }
            if let FieldType::Choice { options, .. } = &field.kind {
                let mut ids = BTreeSet::new();
                if !options.iter().all(|o| !o.id.is_empty() && ids.insert(o.id.as_str())) {
                    return Err(SchemaError::InvalidOptions(field.id.clone()));
                }
            }
        }
        Ok(Self {
            table: table.into(),
            fields,
        })
    }

    /// Table the records are stored in.
    #[must_use]
    pub fn table(&self) -> &str {
        &self.table
    }

    /// All fields, in the order they were given.
    #[must_use]
    pub fn fields(&self) -> &[Field] {
        &self.fields
    }

    /// The field with this id.
    #[must_use]
    pub fn field(&self, id: &str) -> Option<&Field> {
        self.fields.iter().find(|field| field.id == id)
    }

    pub(crate) fn position(&self, id: &str) -> Option<usize> {
        self.fields.iter().position(|field| field.id == id)
    }

    /// The field that holds the order people set by hand.
    pub(crate) fn rank(&self) -> Option<usize> {
        self.fields
            .iter()
            .position(|field| field.kind == FieldType::Rank)
    }
}
