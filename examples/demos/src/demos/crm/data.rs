//! The records of the CRM: companies, the people there, deals with them, tasks, and what happened so far.

use std::rc::Rc;

use nativeview_ui::nativeview_collection_view::prelude::{
    ChoiceOption, Environment, Field, FieldType, Schema, SchemaError, Tint, Titles, UseCollection, use_collection,
};
use nativeview_ui::nativeview_query::{
    Clock, EntityId, EntityRow, EntityStore, EntityValue, FieldMap, Shared, SnapshotStamp,
};

/// 30 December 2026, in days since 1970. The records are about the days around it.
const TODAY: i64 = 20_817;
const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 24 * HOUR_MS;

/// Name, role, and the place of the company in [`COMPANIES`].
const PEOPLE: [(&str, &str, usize); 12] = [
    ("Ann Bell", "Head of purchasing", 0),
    ("Tom Reyes", "Owner", 2),
    ("Ines Duarte", "Operations", 1),
    ("Bob Carr", "Fleet manager", 1),
    ("Mia Vogt", "Managing director", 3),
    ("Oskar Lind", "Facilities", 4),
    ("Priya Nair", "Medical director", 5),
    ("Leo Fontaine", "Buyer", 6),
    ("Greta Holm", "Head of maintenance", 7),
    ("Sam Okafor", "Founder", 8),
    ("Noor Haddad", "Port captain", 9),
    ("Julia Marlow", "Publisher", 11),
];

/// Name, status, city, how many people work there, and the hue of its picture.
const COMPANIES: [(&str, &str, &str, i64, i64); 12] = [
    ("Bright Dairy", "customer", "Lausanne", 42, 150),
    ("Harbour Logistics", "talks", "Rotterdam", 310, 235),
    ("Alpine Outdoor", "lead", "Innsbruck", 18, 25),
    ("Kestrel Studio", "customer", "Lisbon", 9, 300),
    ("Orchid Hotels", "talks", "Vienna", 640, 340),
    ("Northwind Clinics", "customer", "Oslo", 1_250, 200),
    ("Lumen Books", "lead", "Ghent", 24, 75),
    ("Castor Rail", "customer", "Lyon", 2_100, 260),
    ("Juniper Labs", "talks", "Tallinn", 33, 175),
    ("Vela Marine", "lead", "Split", 57, 220),
    ("Pine Security", "former", "Graz", 86, 130),
    ("Marlow Press", "customer", "Bath", 15, 45),
];

/// Title, stage, amount, the company, the person there if there is one, and in how many days it closes.
type Deal = (&'static str, &'static str, f64, usize, Option<usize>, i64);
const DEALS: [Deal; 14] = [
    ("Bright Dairy 2027", "talks", 121_250.0, 0, Some(0), 155),
    ("Harbour fleet", "talks", 64_000.0, 1, Some(3), 62),
    ("Alpine Outdoor shop", "lead", 18_000.0, 2, Some(1), 90),
    ("Harbour cold store", "lead", 42_000.0, 1, Some(2), 118),
    ("Studio renewal", "won", 9_600.0, 3, Some(4), -12),
    ("Orchid lobby screens", "offer", 87_500.0, 4, Some(5), 21),
    ("Clinic booking", "offer", 154_000.0, 5, Some(6), 34),
    ("Spring trial", "lead", 6_500.0, 6, Some(7), 71),
    ("Rail maintenance plan", "talks", 310_000.0, 7, Some(8), 140),
    ("Lab inventory", "offer", 23_400.0, 8, Some(9), 9),
    ("Marina check-in", "lead", 31_000.0, 9, Some(10), 104),
    ("Night patrol app", "lost", 27_000.0, 10, None, -40),
    ("Press archive", "won", 14_800.0, 11, Some(11), -25),
    ("Clinic training", "won", 12_000.0, 5, Some(6), -60),
];

/// What to do, the deal it is for, in how many days it is due if that is known, and whether it is done.
const TASKS: [(&str, usize, Option<i64>, bool); 14] = [
    ("Send the revised offer", 0, Some(-1), false),
    ("Call Ann about delivery", 0, Some(0), false),
    ("Prepare the visit", 1, Some(0), false),
    ("Confirm the hotel room", 5, Some(1), false),
    ("Ask for floor plans", 5, Some(3), false),
    ("Renewal talk", 2, Some(13), false),
    ("Collect feedback from the wards", 6, Some(5), false),
    ("Draft the maintenance schedule", 8, Some(20), false),
    ("Send the lab contract", 9, Some(2), false),
    ("Look for a contact at Pine", 11, None, false),
    ("Check stock", 0, Some(-8), true),
    ("Write to the port authority", 10, Some(45), false),
    ("Archive scans", 12, Some(-20), true),
    ("Quote for training", 13, Some(-61), true),
];

/// What it was, the text, the deal, the person if there was one, how many days ago, and at which hour.
type Event = (&'static str, &'static str, usize, Option<usize>, i64, i64);
const HISTORY: [Event; 12] = [
    ("call", "They want delivery before May. The price is fine.", 0, Some(0), 0, 10),
    ("note", "The second supplier drops out in March.", 0, None, 9, 15),
    ("meeting", "Saw the plant and the cold rooms. Two lines, not three.", 0, Some(0), 21, 9),
    ("email", "Sent the catalogue and last year's figures.", 0, Some(0), 34, 11),
    ("call", "The fleet grows to 60 lorries next year.", 1, Some(3), 2, 14),
    ("note", "Decision in January, together with the cold store.", 1, None, 5, 16),
    ("email", "Asked for screens that work in sunlight.", 5, Some(5), 1, 8),
    ("meeting", "Went through the booking flow with two wards.", 6, Some(6), 6, 13),
    ("call", "Wants to start small in spring.", 2, Some(1), 12, 10),
    ("note", "Tender opens in February.", 8, None, 3, 17),
    ("email", "Contract is with their lawyer.", 9, Some(9), 4, 12),
    ("call", "They went with another product.", 11, None, 40, 15),
];

/// The time that the store writes on changes, on every platform.
struct SinceStart;

impl Clock for SinceStart {
    fn now_ms(&self) -> u64 {
        nativeview_timer::now_ms() as u64
    }
}

/// The day all of this is about, at noon in UTC, so that the records never get old.
fn environment() -> Environment {
    Environment { now_ms: TODAY * DAY_MS + 12 * HOUR_MS, me: None, ..Environment::default() }
}

/// Every table of the CRM.
#[derive(Clone, Copy)]
pub(super) struct Tables {
    pub(super) companies: UseCollection,
    pub(super) people: UseCollection,
    pub(super) deals: UseCollection,
    pub(super) tasks: UseCollection,
    pub(super) history: UseCollection,
}

impl Tables {
    /// All of them with the records of a small company in them, for the component that calls this.
    pub(super) fn filled() -> Result<Self, SchemaError> {
        let store = filled_store();
        let table = |schema: Schema| use_collection(&store, schema, environment);
        Ok(Self {
            companies: table(companies()?),
            people: table(people()?),
            deals: table(deals()?),
            tasks: table(tasks()?),
            history: table(history()?),
        })
    }

    /// The table with this name.
    pub(super) fn named(self, table: &str) -> UseCollection {
        match table {
            "companies" => self.companies,
            "people" => self.people,
            "tasks" => self.tasks,
            "history" => self.history,
            _ => self.deals,
        }
    }

    /// What the records are called that others refer to.
    pub(super) fn names(self) -> Rc<Titles> {
        Rc::new(Titles::new([(self.companies, "name"), (self.people, "name"), (self.deals, "title"), (self.tasks, "title")]))
    }
}

fn option(id: &str, name: &str, tint: Tint) -> ChoiceOption {
    ChoiceOption::new(id).named(name).tinted(tint)
}

fn companies() -> Result<Schema, SchemaError> {
    let status = [
        option("lead", "Lead", Tint::Hue(300)),
        option("talks", "In talks", Tint::Hue(75)),
        option("customer", "Customer", Tint::Hue(150)),
        option("former", "Former", Tint::Gray),
    ];
    Schema::new("companies", vec![
        Field::new("name", FieldType::Text).named("Name"),
        Field::new("status", FieldType::choice(status)).named("Status"),
        Field::new("city", FieldType::Text).named("City"),
        Field::new("size", FieldType::Integer).named("Size"),
        // The hue of its picture.
        Field::new("picture", FieldType::Integer).named("Picture"),
    ])
}

fn people() -> Result<Schema, SchemaError> {
    Schema::new("people", vec![
        Field::new("name", FieldType::Text).named("Name"),
        Field::new("role", FieldType::Text).named("Role"),
        Field::new("company", FieldType::reference("companies")).named("Company"),
        Field::new("email", FieldType::Text).named("Email"),
    ])
}

fn deals() -> Result<Schema, SchemaError> {
    let stages = [
        option("lead", "Lead", Tint::Hue(300)),
        option("talks", "Talks", Tint::Hue(75)),
        option("offer", "Offer", Tint::Hue(235)),
        option("won", "Won", Tint::Hue(150)),
        option("lost", "Lost", Tint::Hue(25)),
    ];
    Schema::new("deals", vec![
        Field::new("title", FieldType::Text).named("Deal"),
        Field::new("stage", FieldType::choice(stages)).named("Stage"),
        Field::new("amount", FieldType::Number).named("Amount"),
        Field::new("company", FieldType::reference("companies")).named("Company"),
        Field::new("contact", FieldType::reference("people")).named("Contact"),
        Field::new("closes", FieldType::Date).named("Closing date"),
        // Where people have put a deal among others.
        Field::new("place", FieldType::Rank),
    ])
}

fn tasks() -> Result<Schema, SchemaError> {
    Schema::new("tasks", vec![
        Field::new("title", FieldType::Text).named("Task"),
        Field::new("done", FieldType::Checkbox).named("Done"),
        Field::new("deal", FieldType::reference("deals")).named("Deal"),
        Field::new("due", FieldType::Date).named("Due date"),
    ])
}

fn history() -> Result<Schema, SchemaError> {
    let kinds = [
        option("call", "Call", Tint::Hue(150)),
        option("meeting", "Meeting", Tint::Hue(235)),
        option("email", "Email", Tint::Hue(75)),
        option("note", "Note", Tint::Gray),
    ];
    Schema::new("history", vec![
        Field::new("text", FieldType::Text).named("Text"),
        Field::new("kind", FieldType::choice(kinds)).named("What"),
        Field::new("person", FieldType::reference("people")).named("With"),
        Field::new("at", FieldType::DateTime).named("When"),
        Field::new("deal", FieldType::reference("deals")).named("Deal"),
    ])
}

fn id(table: &str, at: usize) -> EntityId {
    format!("{table}-{at:02}").as_str().into()
}

fn refer(table: &str, at: usize) -> EntityValue {
    EntityValue::Ref(id(table, at))
}

fn rows<const N: usize, T>(
    table: &str,
    all: [T; N],
    fields: impl Fn(T) -> Vec<(&'static str, EntityValue)>,
) -> Vec<EntityRow> {
    let row = |(at, one)| {
        let fields = fields(one).into_iter().map(|(field, value)| (field.to_owned(), value));
        EntityRow::new(id(table, at), fields.collect::<FieldMap>(), 1)
    };
    all.into_iter().enumerate().map(row).collect()
}

/// The address of somebody at a company, for example `ann@brightdairy.example`.
fn email(name: &str, company: usize) -> String {
    let first = name.split(' ').next().unwrap_or(name);
    let host: String = COMPANIES[company].0.chars().filter(|char| char.is_alphanumeric()).collect();
    format!("{first}@{host}.example").to_lowercase()
}

fn filled_store() -> EntityStore {
    let store = EntityStore::with_clock(Shared::new(SinceStart));
    let day = |away: i64| EntityValue::Int(TODAY + away);
    let fill = |table: &str, rows: Vec<EntityRow>| {
        store.apply_table_snapshot(table, rows, SnapshotStamp::new(1, 1), true);
    };
    fill("companies", rows("companies", COMPANIES, |(name, status, city, size, hue)| {
        vec![
            ("name", name.into()),
            ("status", status.into()),
            ("city", city.into()),
            ("size", EntityValue::Int(size)),
            ("picture", EntityValue::Int(hue)),
        ]
    }));
    fill("people", rows("people", PEOPLE, |(name, role, company)| {
        vec![
            ("name", name.into()),
            ("role", role.into()),
            ("company", refer("companies", company)),
            ("email", email(name, company).into()),
        ]
    }));
    fill("deals", rows("deals", DEALS, |(title, stage, amount, company, contact, closes)| {
        let mut fields = vec![
            ("title", title.into()),
            ("stage", stage.into()),
            ("amount", EntityValue::Float(amount)),
            ("company", refer("companies", company)),
            ("closes", day(closes)),
        ];
        fields.extend(contact.map(|contact| ("contact", refer("people", contact))));
        fields
    }));
    fill("tasks", rows("tasks", TASKS, |(title, deal, due, is_done)| {
        let mut fields =
            vec![("title", title.into()), ("deal", refer("deals", deal)), ("done", EntityValue::Bool(is_done))];
        fields.extend(due.map(|due| ("due", day(due))));
        fields
    }));
    fill("history", rows("history", HISTORY, |(kind, text, deal, person, ago, hour)| {
        let mut fields = vec![
            ("kind", kind.into()),
            ("text", text.into()),
            ("deal", refer("deals", deal)),
            ("at", EntityValue::Int((TODAY - ago) * DAY_MS + hour * HOUR_MS + 20 * 60_000)),
        ];
        fields.extend(person.map(|person| ("person", refer("people", person))));
        fields
    }));
    store
}
