//! Formulas over the fields of a record: [`Formula`].

mod compile;
mod test;

pub use compile::FormulaError;
pub(crate) use compile::{Compiler, Uses};
pub(crate) use test::Test;

use std::ops::{Add, Div, Mul, Not, Sub};

use nativeview_query::{EntityId, EntityValue};

/// How deeply formulas can be nested. A view with one is then well within what a record can be nested.
pub(crate) const MAX_DEPTH: usize = 24;

/// A condition or a value, computed from the fields of a record.
///
/// ```rust
/// use nativeview_collection::{Formula, field};
///
/// // What is worth more than 2,500, belongs to me, and is due within a week.
/// let filter = field("amount").above(2_500)
///     .and(field("owner").equals(Formula::Me))
///     .and(field("due").at_most(Formula::Today + 7));
/// assert_eq!(Formula::from_value(&filter.to_value()), Some(filter));
/// ```
///
/// Whether a formula fits the fields is checked when a view opens, not for every record. An empty value is
/// different from every other, and neither above nor below any.
#[derive(Debug, Clone, PartialEq)]
pub enum Formula {
    /// The same for every record.
    Value(EntityValue),
    /// The value of the field with this id.
    Field(String),
    /// The record itself, as a reference to it says it: `Formula::Id.equals(id)` is true for one record.
    Id,
    /// The current time.
    Now,
    /// The current day.
    Today,
    /// Who is looking. If nobody is signed in, that is different from every person, and from a field without one:
    /// what is assigned to nobody is not assigned to me. It is [`Empty`](Self::Empty) then.
    Me,
    /// The day a point in time belongs to.
    DayOf(Box<Formula>),
    /// True if the condition is not.
    Not(Box<Formula>),
    /// True if all conditions are, so also without any.
    All(Vec<Formula>),
    /// True if one of the conditions is, so never without any.
    Any(Vec<Formula>),
    /// True if there is no value.
    Empty(Box<Formula>),
    /// True if the value is one of these. Several values fit if one of them does.
    OneOf(Box<Formula>, Vec<Formula>),
    /// Compares two values.
    Compare(Comparison, Box<Formula>, Box<Formula>),
    /// Calculates with two numbers. Without one of them, or divided by zero, there is no result.
    Calculate(Arithmetic, Box<Formula>, Box<Formula>),
}

/// How [`Formula::Compare`] compares. Texts compare without regard to case and accents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comparison {
    /// The same value. Two empty ones are the same.
    Equal,
    /// Not the same value.
    Different,
    /// Smaller, earlier, or an option that comes before the other.
    Below,
    /// Not above.
    AtMost,
    /// Larger, later, or an option that comes after the other.
    Above,
    /// Not below.
    AtLeast,
    /// A text with the other in it, or several values with the other among them.
    Contains,
    /// A text that starts with the other.
    StartsWith,
    /// A text that ends with the other.
    EndsWith,
}

/// What [`Formula::Calculate`] does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arithmetic {
    /// `a + b`. A date and a number of days are a date.
    Add,
    /// `a - b`. Two dates are the number of days between them.
    Subtract,
    /// `a * b`.
    Multiply,
    /// `a / b`.
    Divide,
}

/// The value of the field with this id.
pub fn field(id: impl Into<String>) -> Formula {
    Formula::Field(id.into())
}

macro_rules! comparisons {
    ($($(#[$doc:meta])* $name:ident => $comparison:ident,)*) => {
        $(
            $(#[$doc])*
            #[must_use]
            pub fn $name(self, other: impl Into<Self>) -> Self {
                Self::Compare(Comparison::$comparison, Box::new(self), Box::new(other.into()))
            }
        )*
    };
}

impl Formula {
    comparisons! {
        /// See [`Comparison::Equal`].
        equals => Equal,
        /// See [`Comparison::Different`].
        differs => Different,
        /// See [`Comparison::Below`].
        below => Below,
        /// See [`Comparison::AtMost`].
        at_most => AtMost,
        /// See [`Comparison::Above`].
        above => Above,
        /// See [`Comparison::AtLeast`].
        at_least => AtLeast,
        /// See [`Comparison::Contains`].
        contains => Contains,
        /// See [`Comparison::StartsWith`].
        starts_with => StartsWith,
        /// See [`Comparison::EndsWith`].
        ends_with => EndsWith,
    }

    /// True if there is no value.
    #[must_use]
    pub fn empty(self) -> Self {
        Self::Empty(Box::new(self))
    }

    /// The day this point in time belongs to.
    #[must_use]
    pub fn day(self) -> Self {
        Self::DayOf(Box::new(self))
    }

    /// True if the value is one of `options`.
    #[must_use]
    pub fn one_of<V: Into<Self>>(self, options: impl IntoIterator<Item = V>) -> Self {
        Self::OneOf(Box::new(self), options.into_iter().map(Into::into).collect())
    }

    /// Records that it mentions have other ids now, as new ones do once the server knows them. `id` gives those that
    /// have. Returns whether it mentions one of them.
    pub fn rename(&mut self, id: &impl Fn(&EntityId) -> Option<EntityId>) -> bool {
        let all = |formulas: &mut [Self]| formulas.iter_mut().fold(false, |any, formula| formula.rename(id) | any);
        match self {
            Self::Value(value) => value.rename_refs(id),
            Self::Field(_) | Self::Id | Self::Now | Self::Today | Self::Me => false,
            Self::DayOf(a) | Self::Not(a) | Self::Empty(a) => a.rename(id),
            Self::All(tests) | Self::Any(tests) => all(tests),
            Self::OneOf(a, options) => a.rename(id) | all(options),
            Self::Compare(_, a, b) | Self::Calculate(_, a, b) => a.rename(id) | b.rename(id),
        }
    }

    /// True if both conditions are.
    #[must_use]
    pub fn and(self, other: Self) -> Self {
        match self {
            Self::All(mut tests) => {
                tests.push(other);
                Self::All(tests)
            }
            first => Self::All(vec![first, other]),
        }
    }

    /// True if one of the conditions is.
    #[must_use]
    pub fn or(self, other: Self) -> Self {
        match self {
            Self::Any(mut tests) => {
                tests.push(other);
                Self::Any(tests)
            }
            first => Self::Any(vec![first, other]),
        }
    }
}

impl Not for Formula {
    type Output = Self;

    fn not(self) -> Self {
        Self::Not(Box::new(self))
    }
}

macro_rules! operators {
    ($($operator:ident :: $method:ident => $arithmetic:ident,)*) => {
        $(
            impl<T: Into<Formula>> $operator<T> for Formula {
                type Output = Self;

                fn $method(self, other: T) -> Self {
                    Self::Calculate(Arithmetic::$arithmetic, Box::new(self), Box::new(other.into()))
                }
            }
        )*
    };
}

operators! {
    Add::add => Add,
    Sub::sub => Subtract,
    Mul::mul => Multiply,
    Div::div => Divide,
}

macro_rules! literals {
    ($($from:ty => |$value:ident| $literal:expr,)*) => {
        $(
            impl From<$from> for Formula {
                fn from($value: $from) -> Self {
                    Self::Value($literal)
                }
            }
        )*
    };
}

literals! {
    bool => |value| EntityValue::Bool(value),
    i32 => |value| EntityValue::Int(i64::from(value)),
    i64 => |value| EntityValue::Int(value),
    f64 => |value| EntityValue::Float(value),
    &str => |value| EntityValue::Text(value.to_owned()),
    String => |value| EntityValue::Text(value),
    EntityId => |value| EntityValue::Ref(value),
    EntityValue => |value| value,
}
