//! Editing dates and times.

use nativeview_engine::press_focus_target;
use nativeview_engine::semantics::StaticSemanticOracle;
use nativeview_tables::tables::Interaction;

use super::*;

const DAY: &str = "deals-cell-0-0-editor-input";
const SEEN: &str = "deals-cell-0-1-editor-input";
const DAYS: &str = "deals-cell-0-0-editor-calendar";
const SEEN_DAYS: &str = "deals-cell-0-1-editor-calendar";
/// 14:31 on the last day of 2026.
const SEEN_AT: i64 = LAST_DAY * DAY_MS + 52_260_000;

fn sheet() -> Sheet {
    let fields = vec![Field::new("day", FieldType::Date), Field::new("seen", FieldType::DateTime)];
    table_of(fields, &[("day", EntityValue::Int(LAST_DAY)), ("seen", EntityValue::Int(SEEN_AT))])
}

fn is_open(sheet: &Sheet, calendar: &str) -> bool {
    sheet.has(&format!("{calendar}-dialog"))
}

#[test]
fn a_date_is_typed_or_picked() {
    let mut sheet = sheet();
    sheet.open(0, 0, None);
    assert_eq!(sheet.input(DAY), ("2026-12-31".to_owned(), 0, 10));
    assert!(is_open(&sheet, DAYS));
    assert!(sheet.tag_of(&format!("{DAYS}-cell-2026-12-31")).contains("aria-selected=\"true\""));

    // The calendar follows the text as far as that is a date.
    sheet.type_in(DAY, "2027-02-1");
    assert!(sheet.has(&format!("{DAYS}-cell-2027-02-01")));
    sheet.type_in(DAY, "2027-02-14");
    assert!(sheet.tag_of(&format!("{DAYS}-cell-2027-02-14")).contains("aria-selected=\"true\""));
    sheet.type_in(DAY, "2027-02-");
    assert!(!sheet.tag_of(&format!("{DAYS}-cell-2027-02-14")).contains("aria-selected=\"true\""));
    let asked = sheet.asks();
    let day = format!("{DAYS}-cell-2027-02-20");
    sheet.click(&day, 1, EventFlags::EMPTY);
    assert_eq!(sheet.value("a", "day"), EntityValue::Int(LAST_DAY + 51));
    assert_eq!((sheet.is_editing(), sheet.has(DAY)), (false, false));
    assert_ne!(sheet.asks(), asked);
}

#[test]
fn who_types_a_date_has_no_calendar_in_the_way() {
    let mut sheet = sheet();
    sheet.open(0, 0, Some("2"));
    assert!(!is_open(&sheet, DAYS));
    sheet.type_in(DAY, "2027-01-02");
    assert!(!is_open(&sheet, DAYS));
    sheet.key(DAY, "ArrowDown");
    assert!(is_open(&sheet, DAYS));
    assert_eq!(sheet.input(DAY).0, "2027-01-02", "the first one only opens it");
    sheet.key(DAY, "Enter");
    assert_eq!(sheet.value("a", "day"), EntityValue::Int(LAST_DAY + 2));
}

#[test]
fn keys_move_the_day() {
    let mut sheet = sheet();
    sheet.open(0, 0, None);
    for (key, day) in [
        ("ArrowUp", "2026-12-24"), ("ArrowDown", "2026-12-31"), ("ArrowDown", "2027-01-07"), ("PageDown", "2027-02-07"),
        ("PageUp", "2027-01-07"),
    ] {
        sheet.key(DAY, key);
        assert_eq!(sheet.input(DAY).0, day, "{key}");
        assert!(sheet.tag_of(&format!("{DAYS}-cell-{day}")).contains("aria-selected=\"true\""), "{key}");
    }
    // These two belong to the text.
    sheet.key(DAY, "ArrowLeft");
    sheet.key(DAY, "ArrowRight");
    assert_eq!(sheet.input(DAY).0, "2027-01-07");
    sheet.key(DAY, "Enter");
    assert_eq!(sheet.value("a", "day"), EntityValue::Int(LAST_DAY + 7));
}

#[test]
fn without_a_date_the_keys_begin_today() {
    let mut sheet = sheet();
    sheet.set("a", "day", EntityValue::Null);
    let environment = sheet.environment;
    sheet.act(|_| environment.set(Environment { now_ms: LAST_DAY * DAY_MS, ..Environment::default() }));
    sheet.open(0, 0, None);
    assert_eq!(sheet.input(DAY).0, "");
    assert!(sheet.has(&format!("{DAYS}-cell-2026-12-31")));
    sheet.key(DAY, "ArrowDown");
    assert_eq!(sheet.input(DAY).0, "2027-01-07");
    sheet.key(DAY, "Escape");
    assert_eq!((sheet.value("a", "day"), sheet.is_editing()), (EntityValue::Null, false));
}

#[test]
fn another_day_keeps_the_time() {
    let mut sheet = sheet();
    sheet.open(0, 1, None);
    sheet.click(&format!("{SEEN_DAYS}-cell-2026-12-24"), 1, EventFlags::EMPTY);
    assert_eq!(sheet.input(SEEN).0, "2026-12-24 14:31");
    assert!(sheet.is_editing(), "the time may change as well");
    sheet.key(SEEN, "ArrowDown");
    assert_eq!(sheet.input(SEEN).0, "2026-12-31 14:31");
    sheet.key(SEEN, "ArrowUp");
    sheet.key(SEEN, "Enter");
    assert_eq!(sheet.value("a", "seen"), EntityValue::Int(SEEN_AT - 7 * DAY_MS));

    // Without a time, the day begins at midnight.
    sheet.set("a", "seen", EntityValue::Null);
    sheet.open(0, 1, None);
    sheet.type_in(SEEN, "2026-12-24");
    sheet.key(SEEN, "ArrowDown");
    assert_eq!(sheet.input(SEEN).0, "2026-12-31 00:00");
}

#[test]
fn going_through_the_months_is_part_of_the_edit() {
    let mut sheet = sheet();
    sheet.open(0, 0, None);
    sheet.click(&format!("{DAYS}-next-month"), 1, EventFlags::EMPTY);
    assert!(sheet.is_editing() && sheet.has(&format!("{DAYS}-cell-2027-01-20")));
    assert_eq!(sheet.input(DAY).0, "2026-12-31", "looking around changes nothing");
    // Without the calendar, the edit goes on.
    let calendar = sheet.node(&format!("{DAYS}-dialog"));
    sheet.send(|batch, at| batch.push_custom(SurfaceId::ROOT, calendar, at, "close", &[]));
    assert!(sheet.is_editing() && !is_open(&sheet, DAYS));
    sheet.type_in(DAY, "2027-01-01");
    sheet.blur(DAY);
    assert_eq!((sheet.value("a", "day"), sheet.is_editing()), (EntityValue::Int(LAST_DAY + 1), false));
}

/// Whatever people press in the calendar, they can go on typing. A finger, too, keeps the keyboard on the screen.
#[test]
fn the_calendar_leaves_the_focus_in_the_field() {
    let mut sheet = sheet();
    sheet.open(0, 1, None);
    let (store, field) = (sheet.surface.store(), sheet.node(SEEN));
    let mut left = vec![sheet.node(&format!("{SEEN_DAYS}-dialog"))];
    let mut count = 0;
    while let Some(node) = left.pop() {
        assert_eq!(press_focus_target(store, &StaticSemanticOracle, Some(node), Some(field)), Some(field), "{node:?}");
        assert_eq!(store.try_row::<Interaction>(node).and_then(|row| row.tab_index()), None, "{node:?}");
        left.extend(store.children(node));
        count += 1;
    }
    assert!(count > 90, "42 days with their texts: {count}");
}
