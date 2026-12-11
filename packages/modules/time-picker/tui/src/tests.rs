use super::*;
use nativeview_abi::FocusMove;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::tables::{
    AlignItems, ColorSchemeHint, Display, FlexDirection, TextContent,
};
use nativeview_time_picker::{pack_time, TimePickerValue, TIME_NONE};

#[test]
fn segment_navigation_and_stepping_respect_bounds_and_meridiem() {
    assert_eq!(TimeSegment::Hour.next(true, false), TimeSegment::Minute);
    assert_eq!(TimeSegment::Minute.next(true, false), TimeSegment::Hour);
    assert_eq!(TimeSegment::Minute.next(false, false), TimeSegment::Period);
    assert_eq!(TimeSegment::Minute.next(false, true), TimeSegment::Second);
    assert_eq!(TimeSegment::Second.next(false, true), TimeSegment::Period);
    assert_eq!(TimeSegment::Period.prev(false, true), TimeSegment::Second);

    let t = pack_time(14, 30, 0).expect("valid time");
    assert_eq!(
        step_time_segment(t, TIME_NONE, TIME_NONE, 60, TimeSegment::Hour, 1),
        pack_time(15, 30, 0)
    );
    assert_eq!(
        step_time_segment(t, TIME_NONE, TIME_NONE, 60, TimeSegment::Minute, -1),
        pack_time(14, 29, 0)
    );
    assert_eq!(
        step_time_segment(t, TIME_NONE, TIME_NONE, 60, TimeSegment::Period, 1),
        pack_time(2, 30, 0)
    );
    // Clamps against max bound.
    let hi = pack_time(15, 0, 0).expect("valid max");
    assert_eq!(
        step_time_segment(t, TIME_NONE, hi, 60, TimeSegment::Hour, 1),
        Some(hi)
    );
}

#[test]
fn paints_24h_12h_seconds_placeholder_focus_segments_disabled_and_defers() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let t24;
    let t12;
    let tsec;
    let empty;
    let disabled_node;
    let with_child;
    let with_hidden;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .align_items(AlignItems::FlexStart)
            .width(Length::points(36.0 * 8.0))
            .height(Length::points(10.0 * 16.0));

        let mut n1 = tx.spawn();
        n1.edit::<Interaction>().focusable(true).tab_index(Some(0));
        t24 = n1.id();
        TimePickerValue {
            value: pack_time(14, 30, 0).expect("valid time"),
            min: TIME_NONE,
            max: TIME_NONE,
            step_seconds: 60,
            use_24h: true,
            disabled: false,
            placeholder: "HH:MM".into(),
            label: "24h".into(),
            tint: None,
        }
        .write(&mut tx, t24);

        let mut n2 = tx.spawn();
        n2.edit::<Interaction>().focusable(true).tab_index(Some(0));
        t12 = n2.id();
        TimePickerValue {
            value: pack_time(14, 30, 0).expect("valid time"),
            min: TIME_NONE,
            max: TIME_NONE,
            step_seconds: 60,
            use_24h: false,
            disabled: false,
            placeholder: "".into(),
            label: "12h".into(),
            tint: None,
        }
        .write(&mut tx, t12);

        tsec = tx.create();
        TimePickerValue {
            value: pack_time(9, 5, 45).expect("valid time"),
            min: TIME_NONE,
            max: TIME_NONE,
            step_seconds: 15,
            use_24h: true,
            disabled: false,
            placeholder: "".into(),
            label: "Secs".into(),
            tint: None,
        }
        .write(&mut tx, tsec);

        empty = tx.create();
        TimePickerValue {
            value: TIME_NONE,
            min: TIME_NONE,
            max: TIME_NONE,
            step_seconds: 60,
            use_24h: true,
            disabled: false,
            placeholder: "Set time".into(),
            label: "Empty".into(),
            tint: None,
        }
        .write(&mut tx, empty);

        disabled_node = tx.create();
        TimePickerValue {
            value: pack_time(8, 0, 0).expect("valid time"),
            min: TIME_NONE,
            max: TIME_NONE,
            step_seconds: 60,
            use_24h: true,
            disabled: true,
            placeholder: "".into(),
            label: "".into(),
            tint: None,
        }
        .write(&mut tx, disabled_node);

        with_child = tx.create();
        TimePickerValue {
            value: pack_time(11, 11, 0).expect("valid time"),
            min: TIME_NONE,
            max: TIME_NONE,
            step_seconds: 60,
            use_24h: true,
            disabled: false,
            placeholder: "".into(),
            label: "".into(),
            tint: None,
        }
        .write(&mut tx, with_child);
        let mut vc = tx.spawn();
        vc.edit::<TextContent>().text("CustomClock");
        let vcid = vc.id();
        tx.set_children(with_child, &[vcid]);

        with_hidden = tx.create();
        TimePickerValue {
            value: pack_time(7, 45, 0).expect("valid time"),
            min: TIME_NONE,
            max: TIME_NONE,
            step_seconds: 60,
            use_24h: true,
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
            &[t24, t12, tsec, empty, disabled_node, with_child, with_hidden],
        );
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(36, 10);
    register_on(&mut backend);
    backend.commit(&store, &changes).expect("commit");

    let snap = backend.snapshot_text();
    assert!(snap.contains("[ 14:30 ▾ ]"), "expected 24h trigger:\n{snap}");
    assert!(snap.contains("[ 2:30 PM  ▾ ]"), "expected 12h trigger:\n{snap}");
    assert!(snap.contains("[ 09:05:45 ▾ ]"), "expected seconds trigger:\n{snap}");
    assert!(snap.contains("[ Set time ▾ ]"), "expected placeholder trigger:\n{snap}");
    assert!(snap.contains("[ 08:00 ▾ ]"), "expected disabled trigger:\n{snap}");
    assert!(snap.contains("CustomClock"), "visual child must render:\n{snap}");
    assert!(!snap.contains("11:11"), "time picker with visual child must defer:\n{snap}");
    assert!(snap.contains("[ 07:45 ▾ ]"), "hidden child must not defer:\n{snap}");

    // Focus highlights Hour segment with REVERSE+BOLD and Minute segment with UNDERLINE+BOLD.
    assert_eq!(backend.traverse_focus(&store, FocusMove::Next), Some(t24));
    let focused = backend.snapshot_text();
    assert!(focused.contains("┃ 14:30 ▾ ┃"), "expected heavy focus ring:\n{focused}");
    let hour_cell = backend.grid().get(2, 0).expect("hour cell");
    let min_cell = backend.grid().get(5, 0).expect("minute cell");
    assert!(hour_cell.attrs.contains(CellAttrs::REVERSE));
    assert!(min_cell.attrs.contains(CellAttrs::UNDERLINE));

    // Advance focus to 12h picker -> verifies AM/PM segment also receives UNDERLINE.
    assert_eq!(backend.traverse_focus(&store, FocusMove::Next), Some(t12));
    let pm_cell = backend.grid().get(7, 1).expect("PM cell");
    assert!(pm_cell.attrs.contains(CellAttrs::UNDERLINE));
}

#[test]
fn paints_expanded_stepper_popup_dark_mode_and_narrow_widths() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .align_items(AlignItems::FlexStart)
            .width(Length::points(28.0 * 8.0))
            .height(Length::points(10.0 * 16.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .color_scheme(ColorSchemeHint::Dark);

        let expanded = tx.create();
        tx.edit::<Accessibility>(expanded)
            .expanded(Some(AriaTriState::True));
        TimePickerValue {
            value: pack_time(14, 30, 0).expect("valid time"),
            min: TIME_NONE,
            max: TIME_NONE,
            step_seconds: 60,
            use_24h: false,
            disabled: false,
            placeholder: "".into(),
            label: "Alarm".into(),
            tint: None,
        }
        .write(&mut tx, expanded);

        let narrow = tx.create();
        tx.edit::<Layout>(narrow)
            .width(Length::points(3.0 * 8.0))
            .height(Length::points(16.0));
        TimePickerValue {
            value: pack_time(14, 30, 0).expect("valid time"),
            min: TIME_NONE,
            max: TIME_NONE,
            step_seconds: 60,
            use_24h: true,
            disabled: false,
            placeholder: "".into(),
            label: "".into(),
            tint: None,
        }
        .write(&mut tx, narrow);

        tx.set_children(NodeId::ROOT, &[expanded, narrow]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(28, 10);
    register_on(&mut backend);
    backend.commit(&store, &changes).expect("commit");

    let snap = backend.snapshot_text();
    assert!(snap.contains("2:30 PM"), "expected formatted 12h time:\n{snap}");
    assert!(snap.contains('▲') && snap.contains('▼'), "expected stepper arrows:\n{snap}");
    assert!(snap.contains("[▾]"), "expected narrow fallback chevron:\n{snap}");
}
