//! In a browser, the cells of a line belong to a row. Without rows, a browser takes none of this for a table.

use nativeview_style::{PlatformKind, scoped_runtime_platform_kind};

use super::*;

/// What a tag says. Empty if it does not.
fn says(tag: &str, name: &str) -> String {
    let part = tag.split_once(&format!(" {name}=\"")).map(|(_, rest)| rest);
    part.and_then(|rest| rest.split_once('"')).map_or_else(String::new, |(value, _)| value.to_owned())
}

/// The rows: number, level, whether it is open, and the first and last of its cells.
fn rows(sheet: &Grid) -> Vec<String> {
    let html = sheet.page();
    let tags: Vec<&str> = html.split('<').collect();
    // The node with the content of a cell is right inside the one that has the id.
    let cell = |slot: &str| {
        let at = tags.iter().position(|tag| says(tag, "id") == slot).unwrap_or_else(|| panic!("{slot} is nowhere"));
        says(tags[at + 1], "data-testid").trim_start_matches("deals-").to_owned()
    };
    let rows = tags.iter().filter(|tag| says(tag, "role") == "row" && says(tag, "aria-rowindex") != "");
    let mut rows: Vec<_> = rows
        .map(|tag| {
            let owns = says(tag, "aria-owns");
            let cells: Vec<_> = owns.split(' ').collect();
            let parts = ["aria-rowindex", "aria-level", "aria-expanded"].map(|name| says(tag, name));
            let [number, level, is_open] = parts;
            let number: usize = number.parse().unwrap();
            (number, format!("{number} {level} {is_open} {}..{}", cell(cells[0]), cell(cells[cells.len() - 1])))
        })
        .collect();
    rows.sort_unstable();
    rows.into_iter().map(|(_, row)| row).collect()
}

#[test]
fn every_line_is_a_row() {
    let _web = scoped_runtime_platform_kind(PlatformKind::Web);
    let total = Total { field: Some("amount".to_owned()), aggregate: Aggregate::Sum };
    let mut sheet = Grid::show(ViewSpec { totals: vec![total], ..seeing(&["title", "stage", "amount"]) });
    sheet.frame();
    assert_eq!(says(&sheet.tag("deals-grid"), "role"), "grid");
    let found = rows(&sheet);
    assert_eq!(found[0], "1   head-0..head-2");
    assert_eq!(found[1], "2   cell-0-0..cell-0-2");
    assert_eq!((found[5].as_str(), found.len()), ("6   cell-4-0..cell-4-2", 8));
    assert!(found[6].starts_with("7   add.."), "{found:?}");
    assert_eq!(found[7], "8   total-0..total-2");
    // The line that adds a record is a cell with a button in it: rows have nothing but cells.
    assert_eq!(says(&sheet.tag("deals-add"), "role"), "gridcell");
    assert_eq!(sheet.page().matches("role=\"button\"").count(), 1);
}

#[test]
fn rows_say_what_they_are_in() {
    let _web = scoped_runtime_platform_kind(PlatformKind::Web);
    let nest = Some("parent".to_owned());
    let mut sheet = Grid::show(ViewSpec { nest: nest.clone(), ..by_stage() });
    sheet.act(|table| table.set(&"b".into(), "parent", &EntityValue::Ref("a".into())));
    sheet.frame();
    assert_eq!(says(&sheet.tag("deals-grid"), "role"), "treegrid");
    let place = |row: &str| row.rsplit_once(' ').unwrap().0.to_owned();
    // Lead, a, b below it, e, Won, c, d.
    let places: Vec<_> = rows(&sheet).iter().map(|row| place(row)).collect();
    let all = ["1  ", "2 1 true", "3 2 true", "4 3 ", "5 2 ", "6 1 true", "7 2 ", "8 2 "];
    assert_eq!(places, all);
    // Only a row can have a level.
    assert_eq!(says(&sheet.tag("deals-cell-0-0"), "aria-level"), "");
    assert_eq!(says(&sheet.tag("deals-cell-0-0"), "aria-expanded"), "true");
    assert_eq!(says(&sheet.tag("deals-cell-2-0"), "aria-level"), "");

    sheet.act(|table| table.set_open(&[text("lead")], false));
    let places: Vec<_> = rows(&sheet).iter().map(|row| place(row)).collect();
    assert_eq!(places, ["1  ", "2 1 false", "3 1 true", "4 2 ", "5 2 "]);
    // Without groups and levels it is a plain table again.
    sheet.act(|table| table.spec().with_mut(|spec| (spec.groups, spec.nest) = (Vec::new(), None)));
    assert_eq!(says(&sheet.tag("deals-grid"), "role"), "grid");
    assert!(rows(&sheet).iter().all(|row| place(row).ends_with("  ")), "{:?}", rows(&sheet));
}

#[test]
fn other_hosts_have_no_rows() {
    for platform in [PlatformKind::Macos, PlatformKind::Ios, PlatformKind::Android] {
        let _platform = scoped_runtime_platform_kind(platform);
        let mut sheet = Grid::show(by_stage());
        sheet.frame();
        assert!(rows(&sheet).is_empty());
        assert_eq!(says(&sheet.tag("deals-grid"), "role"), "grid");
        assert_eq!(says(&sheet.tag("deals-cell-0-0"), "aria-level"), "1");
    }
}
