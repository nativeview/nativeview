//! From a [`Formula`] over names to a [`Test`] over columns.

use std::fmt;

use nativeview_query::{EntityId, EntityValue};

use crate::column::{CHECKED, Column, Columns, NO_CODE, Text, UNCHECKED, canonical};
use crate::environment::Environment;
use crate::schema::{FieldType, Schema};

use super::test::{Number, Test, TextValue};
use super::{Arithmetic, Comparison, Formula, MAX_DEPTH};

/// Why a formula does not fit a [`Schema`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormulaError {
    /// There is no field with this id.
    UnknownField(String),
    /// These two cannot be compared or calculated with, or not in this way.
    Mismatch(String),
    /// A condition was expected and this is a value, or the other way round.
    NotACondition(String),
    /// It is nested too deeply.
    TooDeep,
}

impl fmt::Display for FormulaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownField(id) => write!(f, "there is no field `{id}`"),
            Self::Mismatch(what) => write!(f, "{what} do not go together"),
            Self::NotACondition(what) => write!(f, "{what} is not a condition"),
            Self::TooDeep => write!(f, "formulas can be nested {MAX_DEPTH} deep"),
        }
    }
}

impl std::error::Error for FormulaError {}

/// What the result of a view depends on besides the values of its records.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Uses {
    /// Positions of the fields, each once.
    pub(crate) fields: Vec<usize>,
    pub(crate) now: bool,
    pub(crate) today: bool,
    pub(crate) me: bool,
    pub(crate) time_zone: bool,
    pub(crate) week_start: bool,
    pub(crate) locale: bool,
}

/// Looks up names, and makes the columns they stand for.
pub(crate) struct Compiler<'a> {
    pub(crate) schema: &'a Schema,
    pub(crate) columns: &'a mut Columns,
    pub(crate) environment: &'a Environment,
    pub(crate) rows: usize,
    pub(crate) uses: Uses,
}

/// What a number means. Only numbers that mean the same can be compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unit {
    /// Written in the formula, so it means what the other side does.
    Literal,
    Plain,
    Day,
    Time,
}

const ONE_VALUE: &str = "one value and this comparison";

/// A compiled part of a formula.
#[derive(Clone)]
enum Part {
    Test(Test),
    /// A field that is a condition by itself. Unlike others, it can be empty.
    Checkbox(usize),
    Number(Number, Unit),
    Text(TextValue),
    /// A field that holds options or records.
    Ids(usize),
    /// A record. `None` is a person who is not signed in.
    Record(Option<String>),
    /// The record that the condition is about.
    Id,
    Nothing,
}

impl Part {
    const fn name(&self) -> &'static str {
        match self {
            Self::Test(_) | Self::Checkbox(_) => "a condition",
            Self::Number(_, Unit::Literal | Unit::Plain) => "a number",
            Self::Number(_, Unit::Day) => "a day",
            Self::Number(_, Unit::Time) => "a point in time",
            Self::Text(_) => "a text",
            Self::Ids(_) => "a choice or reference",
            Self::Record(_) => "a record",
            Self::Id => "the record itself",
            Self::Nothing => "nothing",
        }
    }

    /// A box as the condition that it is checked.
    fn settled(self) -> Self {
        match self {
            Self::Checkbox(field) => Self::Test(checked(field)),
            other => other,
        }
    }
}

fn checked(field: usize) -> Test {
    Test::OneOf(field, [CHECKED].into())
}

fn mismatch(a: &Part, b: &Part) -> FormulaError {
    FormulaError::Mismatch(format!("{} and {}", a.name(), b.name()))
}

impl<'a> Compiler<'a> {
    /// Position and kind of a field that has its column from now on.
    pub(crate) fn field(&mut self, id: &str) -> Result<(usize, &'a FieldType), FormulaError> {
        let field = self
            .schema
            .position(id)
            .ok_or_else(|| FormulaError::UnknownField(id.to_owned()))?;
        if !self.uses.fields.contains(&field) {
            self.uses.fields.push(field);
        }
        let kind = self.kind(field);
        self.columns.require(field, kind, self.rows);
        Ok((field, kind))
    }

    pub(crate) fn column(&mut self, field: usize) -> &mut Column {
        let kind = self.kind(field);
        self.columns.require(field, kind, self.rows)
    }

    /// Compiles a condition.
    pub(crate) fn test(&mut self, formula: &Formula) -> Result<Test, FormulaError> {
        self.condition(formula, MAX_DEPTH)
    }

    fn condition(&mut self, formula: &Formula, depth: usize) -> Result<Test, FormulaError> {
        match self.part(formula, depth)?.settled() {
            Part::Test(test) => Ok(test),
            other => Err(FormulaError::NotACondition(other.name().to_owned())),
        }
    }

    fn conditions(&mut self, tests: &[Formula], depth: usize) -> Result<Vec<Test>, FormulaError> {
        tests.iter().map(|test| self.condition(test, depth)).collect()
    }

    fn part(&mut self, formula: &Formula, depth: usize) -> Result<Part, FormulaError> {
        let depth = depth.checked_sub(1).ok_or(FormulaError::TooDeep)?;
        Ok(match formula {
            Formula::Value(value) => literal(value)?,
            Formula::Field(id) => {
                let (field, kind) = self.field(id)?;
                match kind {
                    FieldType::Text | FieldType::Rank => Part::Text(TextValue::Field(field)),
                    FieldType::Number | FieldType::Integer => {
                        Part::Number(Number::Field(field), Unit::Plain)
                    }
                    FieldType::Date => Part::Number(Number::Field(field), Unit::Day),
                    FieldType::DateTime => Part::Number(Number::Field(field), Unit::Time),
                    FieldType::Checkbox => Part::Checkbox(field),
                    FieldType::Choice { .. } | FieldType::Reference { .. } => Part::Ids(field),
                }
            }
            Formula::Id => Part::Id,
            Formula::Now => {
                self.uses.now = true;
                Part::Number(Number::Constant(self.environment.now_ms as f64), Unit::Time)
            }
            Formula::Today => {
                self.uses.today = true;
                Part::Number(Number::Constant(self.environment.today() as f64), Unit::Day)
            }
            Formula::Me => {
                self.uses.me = true;
                let me = self.environment.me.as_ref().map(|me| me.as_str().to_owned());
                Part::Record(me.filter(|me| !me.is_empty()))
            }
            Formula::DayOf(time) => match self.part(time, depth)? {
                Part::Number(time, Unit::Time) => {
                    self.uses.time_zone = true;
                    Part::Number(Number::DayOf(Box::new(time)), Unit::Day)
                }
                other => return Err(FormulaError::Mismatch(format!("the day and {}", other.name()))),
            },
            Formula::Not(test) => Part::Test(Test::Not(Box::new(self.condition(test, depth)?))),
            Formula::All(tests) => Part::Test(Test::All(self.conditions(tests, depth)?)),
            Formula::Any(tests) => Part::Test(Test::Any(self.conditions(tests, depth)?)),
            Formula::Empty(value) => {
                let value = self.part(value, depth)?;
                Part::Test(self.is_empty(value)?)
            }
            Formula::OneOf(value, options) => {
                let value = self.part(value, depth)?;
                let options = options.iter().map(|option| self.part(option, depth));
                let options = options.collect::<Result<_, _>>()?;
                Part::Test(self.one_of(value, options)?)
            }
            Formula::Compare(comparison, a, b) => {
                let (a, b) = (self.part(a, depth)?, self.part(b, depth)?);
                Part::Test(self.compare(*comparison, a, b)?)
            }
            Formula::Calculate(arithmetic, a, b) => {
                let (a, b) = (self.part(a, depth)?, self.part(b, depth)?);
                calculate(*arithmetic, a, b)?
            }
        })
    }

    fn one_of(&mut self, value: Part, options: Vec<Part>) -> Result<Test, FormulaError> {
        let fields = self.schema.fields();
        let is_many = |part: &Part| matches!(part, Part::Ids(field) if fields[*field].kind.is_many());
        let several = is_many(&value);
        let mut tests = Vec::with_capacity(options.len());
        let mut results = Vec::new();
        for option in options {
            // Several values fit if one of them is the option.
            let comparison = match &option {
                Part::Record(_) | Part::Text(_) if several => Comparison::Contains,
                Part::Ids(_) if several && !is_many(&option) => {
                    // Or if there are none, and the option is a field without a value.
                    tests.push(self.compare(Comparison::Equal, value.clone(), option.clone())?);
                    Comparison::Contains
                }
                _ => Comparison::Equal,
            };
            match (&value, option) {
                // Worked out once for all results. A condition inside a condition would else double its costs.
                (Part::Test(_) | Part::Checkbox(_), Part::Test(result)) => results.push(result),
                (Part::Test(_) | Part::Checkbox(_), Part::Checkbox(field)) => results.push(checked(field)),
                (value, option) => tests.push(self.compare(comparison, value.clone(), option)?),
            }
        }
        if let (Part::Test(value), false) = (value.settled(), results.is_empty()) {
            tests.push(Test::Among(Box::new(value), results));
        }
        Ok(any_of(tests))
    }

    fn kind(&self, field: usize) -> &'a FieldType {
        &self.schema.fields()[field].kind
    }

    fn compare(&mut self, comparison: Comparison, a: Part, b: Part) -> Result<Test, FormulaError> {
        use Comparison::{Contains, Different, Equal};
        let orders = !matches!(
            comparison,
            Contains | Comparison::StartsWith | Comparison::EndsWith
        );
        let equality = matches!(comparison, Equal | Different);
        let or_not = |test: Test| match comparison {
            Different => Test::Not(Box::new(test)),
            _ => test,
        };
        match (a, b) {
            (value, Part::Nothing) | (Part::Nothing, value) if equality => {
                Ok(or_not(self.is_empty(value)?))
            }
            // Nothing is above, below or in anything else, as when a field has no value.
            (_, Part::Nothing) | (Part::Nothing, _) => Ok(Test::Always(false)),
            (Part::Checkbox(field), other) => {
                self.compare(comparison, Part::Checkbox(field).settled(), other)
            }
            (other, Part::Checkbox(field)) => {
                self.compare(comparison, other, Part::Checkbox(field).settled())
            }
            (Part::Test(a), Part::Test(b)) if equality => {
                Ok(or_not(Test::Among(Box::new(a), vec![b])))
            }
            (Part::Number(a, a_unit), Part::Number(b, b_unit))
                if orders && (a_unit == b_unit || a_unit == Unit::Literal || b_unit == Unit::Literal) =>
            {
                Ok(Test::Number(comparison, a, b))
            }
            (Part::Text(a), Part::Text(b)) if equality || !orders => {
                Ok(Test::Text(comparison, a, b))
            }
            (Part::Ids(field), Part::Text(TextValue::Constant(option))) => {
                let FieldType::Choice { many, .. } = *self.kind(field) else {
                    return Err(FormulaError::Mismatch("a reference and a text".to_owned()));
                };
                let code = self.column(field).code(&option.raw);
                self.compare_code(comparison, field, many, Some(code))
            }
            (Part::Ids(field), Part::Record(record)) => {
                let FieldType::Reference { many, .. } = *self.kind(field) else {
                    return Err(FormulaError::Mismatch("a choice and a record".to_owned()));
                };
                let code = record.map(|id| self.column(field).code(&id));
                self.compare_code(comparison, field, many, code)
            }
            (Part::Ids(a), Part::Ids(b)) if equality || comparison == Contains => {
                match (self.kind(a), self.kind(b)) {
                    (FieldType::Choice { .. }, FieldType::Choice { .. }) => {}
                    (FieldType::Reference { table, .. }, FieldType::Reference { table: other, .. })
                        if table == other => {}
                    (FieldType::Reference { .. }, FieldType::Reference { .. }) => {
                        return Err(FormulaError::Mismatch("records of two tables".to_owned()));
                    }
                    _ => return Err(FormulaError::Mismatch("a choice and a record".to_owned())),
                }
                match comparison {
                    Contains if self.kind(a).is_many() => Ok(Test::ContainsIds(a, b)),
                    Contains => Err(FormulaError::Mismatch(ONE_VALUE.to_owned())),
                    _ => Ok(or_not(Test::SameIds(a, b))),
                }
            }
            // Equality works in both directions. Everything else reads from left to right.
            (a @ (Part::Text(_) | Part::Record(_)), b @ Part::Ids(_)) if equality => {
                self.compare(comparison, b, a)
            }
            // Nobody is no record.
            (Part::Id, Part::Record(record)) | (Part::Record(record), Part::Id) if equality => {
                Ok(or_not(record.map_or(Test::Always(false), |id| Test::Is(EntityId(id)))))
            }
            (Part::Id, Part::Id) if equality => Ok(Test::Always(comparison == Equal)),
            (Part::Record(a), Part::Record(b)) if equality => {
                Ok(Test::Always((a.is_some() && a == b) == (comparison == Equal)))
            }
            (a, b) => Err(mismatch(&a, &b)),
        }
    }

    fn is_empty(&self, value: Part) -> Result<Test, FormulaError> {
        Ok(match value {
            Part::Number(number, _) => Test::NoNumber(number),
            Part::Text(text) => Test::NoText(text),
            Part::Ids(field) => Test::OneOf(field, [NO_CODE].into()),
            // A checkbox without a value is not checked.
            Part::Checkbox(field) => Test::OneOf(field, [UNCHECKED].into()),
            Part::Record(record) => Test::Always(record.is_none()),
            Part::Id => Test::Always(false),
            Part::Nothing => Test::Always(true),
            other @ Part::Test(_) => return Err(mismatch(&other, &Part::Nothing)),
        })
    }

    /// Compares a field that holds options or records with one of them, or with nobody, whom no record has.
    fn compare_code(
        &self,
        comparison: Comparison,
        field: usize,
        many: bool,
        code: Option<u32>,
    ) -> Result<Test, FormulaError> {
        let has = code.map_or(Test::Always(false), |code| Test::OneOf(field, [code].into()));
        let choice = matches!(self.kind(field), FieldType::Choice { .. });
        match (comparison, code) {
            (Comparison::Contains, _) if many => Ok(has),
            (Comparison::Equal, _) if !many => Ok(has),
            (Comparison::Different, _) if !many => Ok(Test::Not(Box::new(has))),
            (
                Comparison::Below | Comparison::AtMost | Comparison::Above | Comparison::AtLeast,
                Some(code),
            ) if choice && !many => Ok(Test::Ordered(comparison, field, code)),
            _ => Err(FormulaError::Mismatch(
                if many { "several values and one" } else { ONE_VALUE }.to_owned(),
            )),
        }
    }
}

fn literal(value: &EntityValue) -> Result<Part, FormulaError> {
    Ok(match value {
        EntityValue::Null => Part::Nothing,
        EntityValue::Bool(value) => Part::Test(Test::Always(*value)),
        EntityValue::Int(value) => Part::Number(Number::Constant(*value as f64), Unit::Literal),
        EntityValue::Float(value) => Part::Number(Number::Constant(canonical(*value)), Unit::Literal),
        EntityValue::Text(text) if text.is_empty() => Part::Nothing,
        EntityValue::Text(text) => Part::Text(TextValue::Constant(Text::new(text, None))),
        EntityValue::Ref(id) if id.as_str().is_empty() => Part::Nothing,
        EntityValue::Ref(id) => Part::Record(Some(id.as_str().to_owned())),
        EntityValue::Bytes(_) | EntityValue::List(_) | EntityValue::Map(_) => {
            return Err(FormulaError::Mismatch("formulas and lists, maps or bytes".to_owned()));
        }
    })
}

/// One lookup instead of several, if all of them ask the same field for a code.
fn any_of(tests: Vec<Test>) -> Test {
    let mut codes = Vec::with_capacity(tests.len());
    let mut asked = None;
    for test in &tests {
        match test {
            Test::OneOf(field, one) if asked.is_none_or(|asked| asked == *field) => {
                asked = Some(*field);
                codes.extend_from_slice(one);
            }
            _ => return Test::Any(tests),
        }
    }
    asked.map_or(Test::Always(false), |field| Test::OneOf(field, codes.into()))
}

fn calculate(arithmetic: Arithmetic, a: Part, b: Part) -> Result<Part, FormulaError> {
    use Unit::{Day, Literal, Plain, Time};
    let (Part::Number(left, left_unit), Part::Number(right, right_unit)) = (&a, &b) else {
        return Err(mismatch(&a, &b));
    };
    let unit = match (arithmetic, left_unit, right_unit) {
        (_, Literal, Literal) => Literal,
        (_, Plain | Literal, Plain | Literal) => Plain,
        (Arithmetic::Add | Arithmetic::Subtract, Day, Plain | Literal) => Day,
        (Arithmetic::Add, Plain | Literal, Day) => Day,
        (Arithmetic::Subtract, Day, Day) | (Arithmetic::Subtract, Time, Time) => Plain,
        _ => return Err(mismatch(&a, &b)),
    };
    let (left, right) = (Box::new(left.clone()), Box::new(right.clone()));
    Ok(Part::Number(Number::Calculate(arithmetic, left, right), unit))
}
