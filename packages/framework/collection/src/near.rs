//! Dates by how far they are from today: [`Near`].

use nativeview_query::EntityValue;

use crate::view::GroupBy;

/// A group of dates around today, see [`GroupBy::Ahead`] and [`GroupBy::Ago`].
///
/// ```rust
/// use nativeview_collection::{GroupBy, Near};
/// use nativeview_query::EntityValue;
///
/// // The value of such a group says how many days from today it begins.
/// assert_eq!(Near::of(GroupBy::Ahead, &EntityValue::Int(1)), Some(Near::Tomorrow));
/// assert_eq!(Near::of(GroupBy::Ahead, &EntityValue::Int(2)), Some(Near::Next(7)));
/// assert_eq!(Near::of(GroupBy::Month, &EntityValue::Int(1)), None);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Near {
    /// Before all other groups.
    Earlier,
    /// The last days, this many. Yesterday and the days of a shorter group are not in it.
    Last(u8),
    /// The day before today.
    Yesterday,
    /// The day of the [`Environment`](crate::Environment).
    Today,
    /// The day after today.
    Tomorrow,
    /// The next days, this many. Tomorrow and the days of a shorter group are not in it.
    Next(u8),
    /// After all other groups.
    Later,
}

impl Near {
    /// The group with this value, in a view that is divided in this way.
    #[must_use]
    pub const fn of(by: GroupBy, value: &EntityValue) -> Option<Self> {
        let (is_ahead, start) = match (by, value) {
            (GroupBy::Ahead, EntityValue::Int(start)) => (true, *start),
            (GroupBy::Ago, EntityValue::Int(start)) => (false, *start),
            _ => return None,
        };
        Some(match (is_ahead, start) {
            (_, 0) => Self::Today,
            (true, 1) => Self::Tomorrow,
            (true, 2) => Self::Next(7),
            (true, 8) => Self::Next(30),
            (true, 31) | (false, 1) => Self::Later,
            (false, -1) => Self::Yesterday,
            (false, -2) => Self::Last(7),
            (false, -8) => Self::Last(30),
            (false, -31) | (true, -1) => Self::Earlier,
            _ => return None,
        })
    }
}

/// How many days from today the groups begin.
const STARTS: [i64; 5] = [0, 1, 2, 8, 31];

/// The days before and after today: one side in groups that get longer, and the other side as one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Around {
    pub(crate) today: i64,
    /// Whether it is the days after today that are divided.
    pub(crate) is_ahead: bool,
}

impl Around {
    /// The group a day lies in: how many days from today it begins, below zero for the days before.
    pub(crate) fn start(self, day: i64) -> i64 {
        let away = day - self.today;
        let is_divided = (away > 0) == self.is_ahead;
        let known = if is_divided { &STARTS[..] } else { &STARTS[..2] };
        let start = known.iter().rfind(|start| **start <= away.abs());
        away.signum() * start.copied().unwrap_or_default()
    }

    /// The day of a group that begins there, if it has only one.
    pub(crate) fn only_day(self, start: i64) -> Option<i64> {
        self.days().contains(&start).then_some(self.today + start)
    }

    /// Where the groups begin that are one day each, in order.
    pub(crate) const fn days(self) -> [i64; 2] {
        if self.is_ahead { [0, 1] } else { [-1, 0] }
    }
}
