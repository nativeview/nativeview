use super::*;
use nativeview_abi::FocusMove;
use nativeview_date_picker::{pack_date, DatePickerValue};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_backend_tui::{contrast_ratio, CellAttrs};
use nativeview_tables::tables::{
    AlignItems, ColorSchemeHint, Direction, Display, FlexDirection, Layout, TextContent,
};

#[test]
fn iso_weekday_and_month_year_formatting() {
    // 2026-12-01 is Tuesday (1); 2026-12-11 is Friday (4); 1970-01-01 was Thursday (3).
    assert_eq!(iso_weekday(1970, 1, 1), 3);
    assert_eq!(iso_weekday(2026, 12, 1), 1);
    assert_eq!(iso_weekday(2026, 12, 11), 4);
    assert_eq!(iso_weekday(2024, 2, 29), 3);

    let mut buf = [0u8; 20];
    assert_eq!(format_month_year(2026, 12, &mut buf), "December 2026");
    assert_eq!(format_month_year(2024, 2, &mut buf), "February 2024");
}

#[test]
fn paints_trigger_placeholder_focus_disabled_rtl_and_defers_on_children() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let active;
    let empty;
    let disabled_node;
    let rtl_node;
    let with_child;
    let with_hidden;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .align_items(AlignItems::FlexStart)
            .width(Length::points(36.0 * 8.0))
            .height(Length::points(8.0 * 16.0));

        let mut n1 = tx.spawn();
        n1.edit::<Interaction>().focusable(true).tab_index(Some(0));
        active = n1.id();
        DatePickerValue {
            value: pack_date(2026, 12, 11).expect("valid date"),
            min: pack_date(2026, 1, 1).expect("valid min"),
            max: pack_date(2026, 12, 31).expect("valid max"),
            disabled: false,
            placeholder: "Pick date".into(),
            label: "Date".into(),
            tint: None,
        }
        .write(&mut tx, active);

        empty = tx.create();
        DatePickerValue {
            value: DATE_NONE,
            min: DATE_NONE,
            max: DATE_NONE,
            disabled: false,
            placeholder: "Select date".into(),
            label: "Empty".into(),
            tint: None,
        }
        .write(&mut tx, empty);

        disabled_node = tx.create();
        DatePickerValue {
            value: pack_date(2026, 6, 15).expect("valid date"),
            min: DATE_NONE,
            max: DATE_NONE,
            disabled: true,
            placeholder: "".into(),
            label: "".into(),
            tint: None,
        }
        .write(&mut tx, disabled_node);

        rtl_node = tx.create();
        tx.edit::<Layout>(rtl_node).direction(Direction::Rtl);
        DatePickerValue {
            value: pack_date(2026, 3, 5).expect("valid date"),
            min: DATE_NONE,
            max: DATE_NONE,
            disabled: false,
            placeholder: "".into(),
            label: "".into(),
            tint: None,
        }
        .write(&mut tx, rtl_node);

        with_child = tx.create();
        DatePickerValue {
            value: pack_date(2026, 1, 1).expect("valid date"),
            min: DATE_NONE,
            max: DATE_NONE,
            disabled: false,
            placeholder: "".into(),
            label: "".into(),
            tint: None,
        }
        .write(&mut tx, with_child);
        let mut vc = tx.spawn();
        vc.edit::<TextContent>().text("CustomCalendar");
        let vcid = vc.id();
        tx.set_children(with_child, &[vcid]);

        with_hidden = tx.create();
        DatePickerValue {
            value: pack_date(2026, 7, 4).expect("valid date"),
            min: DATE_NONE,
            max: DATE_NONE,
            disabled: false,
            placeholder: "".into(),
            label: "".into(),
            tint: None,
        }
        .write(&mut tx, with_hidden);
        let hc = tx.create();
        tx.edit::<Layout>(hc).display(Display::None);
        tx.set_children(with_hidden, &[hc]);

        tx.set_children(
            NodeId::ROOT,
            &[active, empty, disabled_node, rtl_node, with_child, with_hidden],
        );
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(36, 8);
    register_on(&mut backend);
    backend.commit(&store, &changes).expect("commit");

    let snap = backend.snapshot_text();
    assert!(snap.contains("[ 2026-12-11 ▾ ]"), "expected compact ISO date trigger:\n{snap}");
    assert!(snap.contains("[ Select date ▾ ]"), "expected placeholder trigger:\n{snap}");
    assert!(snap.contains("[ 2026-06-15 ▾ ]"), "expected disabled date trigger:\n{snap}");
    assert!(snap.contains("[ ▾ 2026-03-05 ]"), "expected RTL date trigger:\n{snap}");
    assert!(snap.contains("CustomCalendar"), "visual child must render:\n{snap}");
    assert!(!snap.contains("2026-01-01"), "date picker with visual child must defer:\n{snap}");
    assert!(snap.contains("[ 2026-07-04 ▾ ]"), "hidden child must not defer:\n{snap}");

    let dis_cell = backend.grid().get(2, 2).expect("disabled cell");
    assert!(dis_cell.attrs.contains(CellAttrs::DIM));

    assert_eq!(backend.traverse_focus(&store, FocusMove::Next), Some(active));
    let focused = backend.snapshot_text();
    assert!(focused.contains("┃ 2026-12-11 ▾ ┃"), "expected heavy focus ring:\n{focused}");
}

#[test]
fn paints_expanded_calendar_grid_dark_mode_bounds_and_narrow_widths() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .align_items(AlignItems::FlexStart)
            .width(Length::points(32.0 * 8.0))
            .height(Length::points(14.0 * 16.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .color_scheme(ColorSchemeHint::Dark);

        let expanded = tx.create();
        tx.edit::<Accessibility>(expanded)
            .expanded(Some(AriaTriState::True));
        DatePickerValue {
            value: pack_date(2026, 12, 11).expect("valid date"),
            min: pack_date(2026, 12, 5).expect("valid min"),
            max: pack_date(2026, 12, 25).expect("valid max"),
            disabled: false,
            placeholder: "".into(),
            label: "Release".into(),
            tint: None,
        }
        .write(&mut tx, expanded);

        let narrow = tx.create();
        tx.edit::<Layout>(narrow)
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(16.0));
        DatePickerValue {
            value: pack_date(2026, 12, 11).expect("valid date"),
            min: DATE_NONE,
            max: DATE_NONE,
            disabled: false,
            placeholder: "".into(),
            label: "".into(),
            tint: None,
        }
        .write(&mut tx, narrow);

        let tiny = tx.create();
        tx.edit::<Layout>(tiny)
            .width(Length::points(8.0))
            .height(Length::points(16.0));
        DatePickerValue {
            value: pack_date(2026, 12, 11).expect("valid date"),
            min: DATE_NONE,
            max: DATE_NONE,
            disabled: false,
            placeholder: "".into(),
            label: "".into(),
            tint: None,
        }
        .write(&mut tx, tiny);

        tx.set_children(NodeId::ROOT, &[expanded, narrow, tiny]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(32, 14);
    register_on(&mut backend);
    backend.commit(&store, &changes).expect("commit");

    let snap = backend.snapshot_text();
    assert!(snap.contains("2026-12-11"), "expected trigger date:\n{snap}");
    assert!(snap.contains("December 2026"), "expected calendar month header:\n{snap}");
    assert!(snap.contains("Mo Tu We Th Fr Sa Su"), "expected weekday header:\n{snap}");
    assert!(snap.contains('‹') && snap.contains('›'), "expected month nav arrows:\n{snap}");
    assert!(snap.contains("11") && snap.contains("31"), "expected month days:\n{snap}");
    assert!(snap.contains("[2026 ▾]"), "expected clipped narrow 8-col trigger:\n{snap}");
}

#[test]
fn six_week_month_rtl_closed_gating_and_selected_day_contrast() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Row)
            .align_items(AlignItems::FlexStart)
            .width(Length::points(60.0 * 8.0))
            .height(Length::points(14.0 * 16.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .color_scheme(ColorSchemeHint::Dark);

        // March 2026 starts on Sunday -> spans 6 weeks (days 30 & 31 sit in week row 5).
        let six_week = tx.create();
        tx.edit::<Accessibility>(six_week)
            .expanded(Some(AriaTriState::True));
        DatePickerValue {
            value: pack_date(2026, 3, 31).expect("valid date"),
            min: DATE_NONE,
            max: DATE_NONE,
            disabled: false,
            placeholder: "".into(),
            label: "Mar".into(),
            tint: None,
        }
        .write(&mut tx, six_week);

        // Closed picker with tall explicit bounds must NOT paint calendar popup.
        let closed_tall = tx.create();
        tx.edit::<Layout>(closed_tall)
            .width(Length::points(24.0 * 8.0))
            .height(Length::points(12.0 * 16.0));
        DatePickerValue {
            value: pack_date(2026, 8, 15).expect("valid date"),
            min: DATE_NONE,
            max: DATE_NONE,
            disabled: false,
            placeholder: "".into(),
            label: "Closed".into(),
            tint: None,
        }
        .write(&mut tx, closed_tall);

        // Narrow w=6 trigger must still show date prefix.
        let w6 = tx.create();
        tx.edit::<Layout>(w6)
            .width(Length::points(6.0 * 8.0))
            .height(Length::points(16.0));
        DatePickerValue {
            value: pack_date(2026, 5, 1).expect("valid date"),
            min: DATE_NONE,
            max: DATE_NONE,
            disabled: false,
            placeholder: "".into(),
            label: "".into(),
            tint: None,
        }
        .write(&mut tx, w6);

        tx.set_children(NodeId::ROOT, &[six_week, closed_tall, w6]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(60, 14);
    register_on(&mut backend);
    backend.commit(&store, &changes).expect("commit");
    let snap = backend.snapshot_text();
    assert!(snap.contains("March 2026"), "expected March 2026 header:\n{snap}");
    assert!(snap.contains("30") && snap.contains("31"), "6-week month must show days 30 & 31:\n{snap}");
    assert!(!snap.contains("August 2026"), "closed tall picker must not paint calendar popup:\n{snap}");
    assert!(snap.contains("[202▾]"), "w=6 must keep 3 label cols:\n{snap}");

    // Selected day 31 must use contrasting ink over accent fill WITHOUT CellAttrs::REVERSE.
    let mut found_selected = false;
    for y in 0..14u16 {
        for x in 0..24u16 {
            if backend.grid().glyph_str(x, y) == "3"
                && backend.grid().glyph_str(x + 1, y) == "1"
                && backend.grid().get(x, y).is_some_and(|c| c.attrs.contains(CellAttrs::BOLD))
            {
                let cell = backend.grid().get(x, y).expect("day 31 cell");
                assert!(!cell.attrs.contains(CellAttrs::REVERSE), "must not combine accent fill + REVERSE");
                let fg = cell.fg.to_rgb().map(|(r, g, b)| ColorRgba::rgb(r, g, b)).expect("fg");
                let bg = backend.grid().cell_bg_rgba(x, y);
                assert!(contrast_ratio(fg, bg) >= 4.5, "selected day contrast must be >= 4.5:1");
                found_selected = true;
            }
        }
    }
    assert!(found_selected, "expected bold selected day 31 cell:\n{snap}");
}
