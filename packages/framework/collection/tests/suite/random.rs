//! Random records, views and edits, the same in every run of a seed.

use nativeview_collection::{
    Aggregate, Environment, Formula, Group, GroupBy, Order, Sort, Total, ViewSpec, field,
    rank_between,
};
use nativeview_i18n::{LocaleId, TimeZoneId, Weekday};
use nativeview_query::{EntityId, EntityValue, FieldMap};

use crate::{reference, text};

pub struct Random(u64);

pub const KINDS: [&str; 12] = [
    "title", "stage", "tags", "owner", "watchers", "amount", "seats", "done", "due", "made", "place", "above",
];
const TITLES: [&str; 14] = [
    "Acme", "acme", "Ärger", "Arger", "item 2", "item 10", "Zebra", "Émile", "emile", "straße", "Öl", "10",
    "  Zoo", "\u{301}",
];
const DAY: i64 = 86_400_000;

impl Random {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    pub fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % bound
    }

    pub fn one_in(&mut self, chances: usize) -> bool {
        self.below(chances) == 0
    }

    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }

    pub fn id(&mut self) -> EntityId {
        EntityId(format!("r{}", self.below(40)))
    }

    fn person(&mut self) -> EntityValue {
        let id = format!("p{}", self.below(4));
        reference(&id)
    }

    fn day(&mut self) -> i64 {
        // Around the turn of 2023 to 2024, with a leap day and both changes of the clocks.
        19_600 + self.below(500) as i64
    }

    fn time(&mut self) -> i64 {
        self.day() * DAY + self.below(DAY as usize) as i64
    }

    fn quarters(&mut self) -> f64 {
        (self.below(200) as f64 - 100.0) / 4.0
    }

    /// A value for a field, now and then one that does not belong there.
    pub fn value(&mut self, id: &str) -> EntityValue {
        if self.one_in(12) {
            return match self.below(8) {
                0 => EntityValue::Null,
                1 => text(""),
                2 => text("Nope"),
                3 => EntityValue::Float(f64::NAN),
                4 => EntityValue::Float(f64::INFINITY),
                // Too far away for a date, and a multiple of the size of all ranges.
                5 => EntityValue::Int(1 << 62),
                6 => EntityValue::List(vec![EntityValue::Int(1), text("hot"), text("hot")]),
                _ => EntityValue::Bytes(vec![1]),
            };
        }
        match id {
            "title" => text(self.pick(&TITLES)),
            "stage" => text(self.pick(&["lead", "talk", "offer", "won", "lost", "gone", "ask"])),
            "tags" => {
                let count = self.below(4);
                let tags = ["hot", "big", "old", "new", "odd"];
                EntityValue::List((0..count).map(|_| text(self.pick(&tags))).collect())
            }
            "owner" => self.person(),
            "watchers" => {
                let count = self.below(4);
                EntityValue::List((0..count).map(|_| self.person()).collect())
            }
            "amount" => {
                let quarters = self.quarters();
                EntityValue::Float(*self.pick(&[-0.0, 0.0, 2.5, quarters]))
            }
            // Some whole numbers with a point, and some that are none or too large for one.
            "seats" if self.one_in(8) => {
                EntityValue::Float(*self.pick(&[3.0, -2.0, 1.5, 1e300, 9_223_372_036_854_775_808.0]))
            }
            "seats" => EntityValue::Int(self.below(9) as i64 - 4),
            "done" => EntityValue::Bool(self.one_in(2)),
            "due" => EntityValue::Int(self.day()),
            "made" => EntityValue::Int(self.time()),
            "place" => text(&self.rank()),
            "above" => EntityValue::Ref(self.id()),
            other => panic!("{other}"),
        }
    }

    fn rank(&mut self) -> String {
        let mut rank = rank_between(None, None).unwrap();
        for _ in 0..self.below(12) {
            rank = rank_between(Some(&rank), None).unwrap();
        }
        rank
    }

    pub fn record(&mut self) -> FieldMap {
        let mut record = FieldMap::new();
        for id in KINDS {
            if !self.one_in(6) {
                record.insert(id.to_owned(), self.value(id));
            }
        }
        record
    }

    pub fn environment(&mut self) -> Environment {
        let zones = ["UTC", "Europe/Berlin", "America/New_York", "Asia/Kolkata"];
        Environment {
            now_ms: self.time(),
            time_zone: TimeZoneId::parse(self.pick(&zones)).unwrap(),
            locale: LocaleId::parse(self.pick(&["en-US", "de-DE", "sv-SE"])).unwrap(),
            week_start: *self.pick(&[Weekday::Monday, Weekday::Sunday, Weekday::Saturday]),
            me: (!self.one_in(4)).then(|| EntityId(format!("p{}", self.below(4)))),
        }
    }

    pub fn filter(&mut self, depth: usize) -> Formula {
        if depth > 0 && self.one_in(2) {
            let (a, b) = (self.filter(depth - 1), self.filter(depth - 1));
            return match self.below(3) {
                0 => a.and(b),
                1 => a.or(b),
                _ => !a,
            };
        }
        let title = *self.pick(&["ac", "E", "ä", "2", "", "nothing"]);
        match self.below(33) {
            0 => field("title").contains(title),
            1 => field("title").starts_with(title),
            2 => field("title").ends_with(title),
            3 => field("title").equals("ACME"),
            4 => field("title").differs("emile"),
            5 => field("stage").equals(*self.pick(&["lead", "won", "gone", "never"])),
            6 => field("stage").differs("lost"),
            7 => field("stage").at_least("offer"),
            8 => field("stage").below("offer"),
            9 => field("stage").one_of(["lead", "ask"]),
            10 => field("tags").contains("hot"),
            11 => Formula::OneOf(
                Box::new(field("tags")),
                vec!["big".into(), Formula::Value(EntityValue::Null)],
            ),
            12 => field("owner").equals(Formula::Me),
            13 => field("owner").differs(Formula::Me),
            14 => field("watchers").contains(field("owner")),
            15 => field("amount").above(self.quarters()),
            16 => (field("amount") * 2 + field("seats")).at_most(self.quarters()),
            17 => (field("amount") / field("seats")).below(1),
            18 => field("done"),
            19 => field("done").equals(false),
            20 => field("due").at_most(Formula::Today + 30),
            21 => field("made").day().equals(field("due")),
            22 => field("made").above(Formula::Now),
            23 => field("owner").one_of([Formula::Me]),
            24 => field("watchers").one_of([field("owner")]),
            25 => field("done").one_of([field("title").empty(), field("amount").above(0)]),
            26 => field("title").contains("\u{301}"),
            27 => field("done").one_of([Formula::Value(EntityValue::Null)]),
            28 => field("done").equals(EntityValue::Null),
            29 => field("due").equals(Formula::Today + 1),
            30 => Formula::Id.equals(self.id()),
            31 => Formula::Id.one_of([Formula::Me, self.id().into()]),
            _ => field(*self.pick(&KINDS)).empty(),
        }
    }

    fn order(&mut self) -> Order {
        *self.pick(&[Order::Ascending, Order::Descending])
    }

    fn group(&mut self) -> Group {
        let spans = [
            GroupBy::Day,
            GroupBy::Week,
            GroupBy::Month,
            GroupBy::Quarter,
            GroupBy::Year,
            GroupBy::Ahead,
            GroupBy::Ago,
        ];
        let id = *self.pick(&KINDS);
        let by = match id {
            "due" | "made" if !self.one_in(4) => *self.pick(&spans),
            "title" if self.one_in(2) => GroupBy::Initial,
            "amount" | "seats" if self.one_in(2) => {
                let (start, size) = *self.pick(&[(2.0, 4.0), (0.0, 0.1)]);
                GroupBy::Range { start, size }
            }
            _ => GroupBy::Value,
        };
        Group {
            order: self.order(),
            hide_empty: self.one_in(3),
            ..Group::by(id, by)
        }
    }

    pub fn view(&mut self) -> ViewSpec {
        let sorts = self.below(3);
        let totals = [
            Total::count(),
            Total::of(Aggregate::Filled, *self.pick(&KINDS)),
            Total::of(Aggregate::Empty, *self.pick(&KINDS)),
            Total::of(Aggregate::Distinct, *self.pick(&KINDS)),
            Total::of(Aggregate::Sum, "amount"),
            Total::of(Aggregate::Average, "seats"),
            Total::of(Aggregate::Min, *self.pick(&["amount", "due", "made"])),
            Total::of(Aggregate::Max, *self.pick(&["amount", "seats", "due"])),
        ];
        ViewSpec {
            filter: (!self.one_in(4)).then(|| self.filter(2)),
            sort: (0..sorts)
                .map(|_| Sort {
                    field: (*self.pick(&KINDS)).to_owned(),
                    order: self.order(),
                })
                .collect(),
            groups: (0..self.below(4)).map(|_| self.group()).collect(),
            totals: totals.into(),
            nest: self.one_in(2).then(|| "above".to_owned()),
            ..ViewSpec::default()
        }
    }
}
