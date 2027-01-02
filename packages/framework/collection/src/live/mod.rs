//! A view that is open: its records, divided, ordered and added up.

pub(crate) mod exact_sum;
pub(crate) mod level;
pub(crate) mod nest;
mod ranges;
mod totals;
pub(crate) mod tree;

use std::fmt;

use crate::batch::{Batch, Changed};
use crate::column::{CHECKED, Column, UNCHECKED};
use crate::environment::Span;
use crate::formula::{Compiler, FormulaError, Test, Uses};
use crate::near::Around;
use crate::schema::FieldType;
use crate::view::{Aggregate, Group, GroupBy, Order, Total, ViewSpec};

use level::{Divide, Key, Level};
use nest::Nest;
use ranges::Ranges;
use totals::TotalOf;
use tree::{Block, Branch, Rows, Shape};

/// Why a view cannot open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewError {
    /// The filter does not fit the schema.
    Filter(FormulaError),
    /// A sort, a group or a total names a field that is not there.
    UnknownField(String),
    /// This field does not refer to one record of the same table, so it cannot say what is below what.
    Nest(String),
    /// The values of this field cannot be divided in this way.
    Group(String),
    /// The values of this field cannot be made into this total.
    Total(Option<String>, Aggregate),
}

impl fmt::Display for ViewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Filter(error) => write!(f, "in the filter, {error}"),
            Self::UnknownField(id) => write!(f, "there is no field `{id}`"),
            Self::Nest(id) => write!(f, "`{id}` does not refer to one record of the same table"),
            Self::Group(id) => write!(f, "`{id}` cannot be grouped in this way"),
            Self::Total(Some(id), aggregate) => write!(f, "`{id}` has no {aggregate:?}"),
            Self::Total(None, aggregate) => write!(f, "{aggregate:?} needs a field"),
        }
    }
}

impl std::error::Error for ViewError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Filter(error) => Some(error),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub(crate) struct LiveView {
    pub(crate) spec: ViewSpec,
    pub(crate) shape: Shape,
    pub(crate) uses: Uses,
    pub(crate) root: Branch,
    /// Counts the changes of what the view shows.
    pub(crate) revision: u64,
    /// The field that holds the order, if people set it by hand.
    pub(crate) rank: Option<usize>,
    /// What is below what, if the view asks for that.
    pub(crate) nest: Option<Box<Nest>>,
    filter: Option<Test>,
}

impl LiveView {
    pub(crate) fn compile(spec: ViewSpec, mut compiler: Compiler<'_>) -> Result<Self, ViewError> {
        let filter = match &spec.filter {
            Some(filter) => Some(compiler.test(filter).map_err(ViewError::Filter)?),
            None => None,
        };
        let mut sort = Vec::with_capacity(spec.sort.len().max(1));
        for key in &spec.sort {
            let (field, kind) = compiler.known(&key.field)?;
            compiler.sorts(field, kind);
            sort.push((field, key.order));
        }
        if let (true, Some(rank)) = (sort.is_empty(), compiler.schema.rank()) {
            compiler.known(&compiler.schema.fields()[rank].id)?;
            sort.push((rank, Order::Ascending));
        }
        let nest = spec.nest.as_ref().map(|field| nested(field, &mut compiler)).transpose()?;
        let levels = spec.groups.iter().map(|group| level(group, &mut compiler));
        let levels = levels.collect::<Result<Vec<Level>, _>>()?;
        let by_hand = |(field, order): &(usize, Order)| {
            let ranked = compiler.schema.fields()[*field].kind == FieldType::Rank;
            // The records of a group share the value that divides them, so it cannot order them.
            let divides = levels.iter().any(|level| level.field == *field);
            (ranked && !divides && *order == Order::Ascending).then_some(*field)
        };
        let rank = sort.first().and_then(by_hand);
        let totals = spec.totals.iter().map(|asked| total(asked, &mut compiler));
        let totals = totals.collect::<Result<_, _>>()?;
        let shape = Shape { levels, sort, totals };
        Ok(Self {
            root: shape.root(),
            shape,
            uses: compiler.uses,
            revision: 0,
            rank,
            nest,
            filter,
            spec,
        })
    }

    /// Takes out what changes, while the old values are still there.
    pub(crate) fn leave(&mut self, rows: Rows<'_>, batch: &Batch) {
        let matters = |change: &Changed<'_>| change.has_any(self.uses.fields.iter().copied());
        if let Some(nest) = &mut self.nest {
            return nest.leave(&self.shape, &mut self.root, rows, batch, matters);
        }
        let lets_in = |change: &Changed<'_>| lets_in(self.filter.as_ref(), rows, change.row);
        for change in batch.changes().filter(|change| change.was_there && matters(change) && lets_in(change)) {
            let block = Block { root: change.row, rows: &[change.row], is_placed: true };
            self.shape.note(&mut self.root, 0, rows, None, block, false);
        }
    }

    /// Puts it in again where the new values say.
    pub(crate) fn enter(&mut self, rows: Rows<'_>, batch: &Batch) {
        let uses = std::mem::take(&mut self.uses.fields);
        let matters = |change: &Changed<'_>| change.is_there && change.has_any(uses.iter().copied());
        self.put_in(rows, batch.changes().filter(matters).map(|change| change.row));
        self.uses.fields = uses;
    }

    /// Puts in all rows there are.
    pub(crate) fn fill(&mut self, rows: Rows<'_>) {
        if let Some(nest) = &mut self.nest {
            nest.link_all(rows);
        }
        self.put_in(rows, rows.all());
        self.revision += 1;
    }

    /// Whether the filter lets a row in.
    pub(crate) fn lets_in(&self, rows: Rows<'_>, row: u32) -> bool {
        lets_in(self.filter.as_ref(), rows, row)
    }

    fn put_in(&mut self, rows: Rows<'_>, changed: impl Iterator<Item = u32>) {
        let lets_in = |row: u32| lets_in(self.filter.as_ref(), rows, row);
        match &mut self.nest {
            Some(nest) => nest.enter(&self.shape, &mut self.root, rows, changed, lets_in),
            None => {
                for row in changed.filter(|row| lets_in(*row)) {
                    let block = Block { root: row, rows: &[row], is_placed: true };
                    self.shape.note(&mut self.root, 0, rows, None, block, true);
                }
            }
        }
        if self.shape.settle(&mut self.root, 0, rows, self.nest.as_deref()) {
            self.revision += 1;
        }
    }
}

fn lets_in(filter: Option<&Test>, rows: Rows<'_>, row: u32) -> bool {
    filter.is_none_or(|filter| filter.holds(rows, row as usize))
}

impl<'a> Compiler<'a> {
    fn known(&mut self, id: &str) -> Result<(usize, &'a FieldType), ViewError> {
        self.field(id).map_err(|_| ViewError::UnknownField(id.to_owned()))
    }

    /// The view needs the order of the values of a field.
    fn sorts(&mut self, field: usize, kind: &FieldType) {
        if *kind == FieldType::Text {
            self.uses.locale = true;
            let locale = &self.environment.locale;
            self.columns.require(field, kind, self.rows).sort_in(locale);
        }
    }
}

fn nested(id: &str, compiler: &mut Compiler<'_>) -> Result<Box<Nest>, ViewError> {
    let (field, kind) = compiler.known(id)?;
    match kind {
        FieldType::Reference { table, many: false } if table == compiler.schema.table() => {
            Ok(Box::new(Nest::new(field)))
        }
        _ => Err(ViewError::Nest(id.to_owned())),
    }
}

fn level(group: &Group, compiler: &mut Compiler<'_>) -> Result<Level, ViewError> {
    let (field, kind) = compiler.known(&group.field)?;
    let around = match group.by {
        GroupBy::Ahead | GroupBy::Ago => {
            Some(Around { today: compiler.environment.today(), is_ahead: group.by == GroupBy::Ahead })
        }
        _ => None,
    };
    let span = match group.by {
        GroupBy::Day => Some(Span::Day),
        GroupBy::Week => Some(Span::Week),
        GroupBy::Month => Some(Span::Month),
        GroupBy::Quarter => Some(Span::Quarter),
        GroupBy::Year => Some(Span::Year),
        GroupBy::Ahead | GroupBy::Ago => around.map(Span::Around),
        GroupBy::Value | GroupBy::Range { .. } | GroupBy::Initial => None,
    };
    let divide = match (group.by, span, kind) {
        (GroupBy::Value, _, _) => Divide::Value,
        (_, Some(span), FieldType::Date) => Divide::Days(span),
        (_, Some(span), FieldType::DateTime) => Divide::Times(span),
        (GroupBy::Range { start, size }, _, FieldType::Number | FieldType::Integer) => {
            let ranges = Ranges::new(start, size);
            Divide::Range(ranges.ok_or_else(|| ViewError::Group(group.field.clone()))?)
        }
        (GroupBy::Initial, _, FieldType::Text) => Divide::Initial,
        _ => return Err(ViewError::Group(group.field.clone())),
    };
    compiler.sorts(field, kind);
    compiler.uses.time_zone |= matches!(divide, Divide::Times(_));
    compiler.uses.week_start |= span == Some(Span::Week);
    compiler.uses.today |= around.is_some();
    let mut always = match kind {
        _ if group.hide_empty => Vec::new(),
        FieldType::Checkbox => vec![Key::Code(UNCHECKED), Key::Code(CHECKED)],
        FieldType::Choice { options, .. } => {
            let column: &Column = compiler.column(field);
            let codes = options.iter().filter_map(|option| column.known_code(&option.id));
            codes.map(Key::Code).collect()
        }
        _ => around.map_or_else(Vec::new, |around| around.days().map(|start| Key::Number(start as f64)).into()),
    };
    if group.order == Order::Descending {
        always.reverse();
    }
    Ok(Level {
        field,
        divide,
        order: group.order,
        always,
    })
}

fn total(total: &Total, compiler: &mut Compiler<'_>) -> Result<TotalOf, ViewError> {
    let refused = || ViewError::Total(total.field.clone(), total.aggregate);
    let aggregate = total.aggregate;
    let field = match (&total.field, aggregate) {
        (None, Aggregate::Count) => None,
        (None, _) | (_, Aggregate::Count) => return Err(refused()),
        (Some(id), _) => {
            let (field, kind) = compiler.known(id)?;
            let adds_up = matches!(kind, FieldType::Number | FieldType::Integer);
            let has_ends = adds_up || matches!(kind, FieldType::Date | FieldType::DateTime);
            let fits = match aggregate {
                Aggregate::Sum | Aggregate::Average => adds_up,
                Aggregate::Min | Aggregate::Max => has_ends,
                _ => true,
            };
            if !fits {
                return Err(refused());
            }
            Some(field)
        }
    };
    Ok(TotalOf { aggregate, field })
}
