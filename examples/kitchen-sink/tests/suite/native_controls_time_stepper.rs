//! Headless bidirectional reactive sync tests for Rows 10–11 (`NativeTimePicker`, `NativeStepper`)
//! of Kitchen Sink's `NativeControlsCard`.

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_engine::{RuntimeApp, Viewport};
use nativeview_stepper::{Stepper as StepperTable, StepperEventBufExt};
use nativeview_tables::TestIdExt;
use nativeview_time_picker::{pack_time, TimePicker as TimePickerTable, TimePickerEventBufExt, TIME_NONE};

use crate::common::press_test_id;
use crate::native_controls::{open_forms_headless, status_text, subtree_text};

#[test]
fn native_controls_headless_reactive_sync_time_picker_and_stepper() {
    let (mut app, mut headless) = open_forms_headless(Viewport {
        width: 1280.0,
        height: 900.0,
        scale_factor: 1.0,
    });

    // Row 10: NativeTimePicker initial baseline (09:30, bounds 08:00..=18:00, 12h).
    let tp_id = app
        .surface()
        .store()
        .get_by_test_id("ks-native-time-picker")
        .expect("ks-native-time-picker mounted");
    {
        let store = app.surface().store();
        assert!(store.children(tp_id).is_empty());
        let row = store.try_row::<TimePickerTable>(tp_id).unwrap();
        assert_eq!(row.value(), pack_time(9, 30, 0).unwrap());
        assert_eq!(row.min(), pack_time(8, 0, 0).unwrap());
        assert_eq!(row.max(), pack_time(18, 0, 0).unwrap());
        assert!(!row.use_24h());
        assert_eq!(subtree_text(&app, "ks-native-time-readout"), "09:30");
        assert_eq!(subtree_text(&app, "ks-styled-time-readout"), "9:30 AM");
    }

    // Valid change, out-of-range low/high clamp, and clear (TIME_NONE).
    for (frame, raw_secs, expected_secs, expected_hm) in [
        (3, pack_time(14, 15, 0).unwrap(), pack_time(14, 15, 0).unwrap(), "14:15"),
        (4, pack_time(6, 0, 0).unwrap(), pack_time(8, 0, 0).unwrap(), "08:00"),
        (5, pack_time(22, 30, 0).unwrap(), pack_time(18, 0, 0).unwrap(), "18:00"),
        (6, TIME_NONE, TIME_NONE, "none"),
    ] {
        let mut batch = EventBatchBuf::new();
        batch.push_time_picker_change(SurfaceId::ROOT, tp_id, TimestampUs(frame * 10_000), raw_secs);
        assert!(app.dispatch_events(batch.as_validated()));
        app.commit_to(FrameId(frame), &mut headless).unwrap();
        let store = app.surface().store();
        assert_eq!(
            store.try_row::<TimePickerTable>(tp_id).unwrap().value(),
            expected_secs
        );
        assert_eq!(subtree_text(&app, "ks-native-time-readout"), expected_hm);
        assert!(status_text(&app).contains(&format!("time={expected_hm} ")));
    }

    // Reverse sync: styled preset 14:45 + 24h toggle update NativeTimePicker row & status.
    press_test_id(&mut app, &mut headless, "ks-styled-time-preset-1445", 7);
    {
        let store = app.surface().store();
        assert_eq!(
            store.try_row::<TimePickerTable>(tp_id).unwrap().value(),
            pack_time(14, 45, 0).unwrap()
        );
        assert_eq!(subtree_text(&app, "ks-styled-time-readout"), "2:45 PM");
        assert!(status_text(&app).contains("time=14:45 time_24h=0"));
    }
    press_test_id(&mut app, &mut headless, "ks-styled-time-24h-toggle", 8);
    {
        let store = app.surface().store();
        assert!(store.try_row::<TimePickerTable>(tp_id).unwrap().use_24h());
        assert_eq!(subtree_text(&app, "ks-styled-time-readout"), "14:45");
        assert!(status_text(&app).contains("time=14:45 time_24h=1"));
    }

    // Row 11: NativeStepper initial baseline (value=3, 0..=10, step=1, wraps=false).
    let st_id = app
        .surface()
        .store()
        .get_by_test_id("ks-native-stepper")
        .expect("ks-native-stepper mounted");
    {
        let store = app.surface().store();
        assert!(store.children(st_id).is_empty());
        let row = store.try_row::<StepperTable>(st_id).unwrap();
        assert_eq!(row.value(), 3.0);
        assert_eq!(row.min(), 0.0);
        assert_eq!(row.max(), 10.0);
        assert_eq!(row.step(), 1.0);
        assert!(!row.wraps());
        assert_eq!(subtree_text(&app, "ks-native-stepper-readout"), "3");
    }

    // Change + Commit + out-of-range clamp.
    {
        let mut batch = EventBatchBuf::new();
        batch.push_stepper_change(SurfaceId::ROOT, st_id, TimestampUs(90_000), 6.0);
        batch.push_stepper_commit(SurfaceId::ROOT, st_id, TimestampUs(91_000), 6.0);
        assert!(app.dispatch_events(batch.as_validated()));
        app.commit_to(FrameId(9), &mut headless).unwrap();
        let store = app.surface().store();
        assert_eq!(store.try_row::<StepperTable>(st_id).unwrap().value(), 6.0);
        assert_eq!(subtree_text(&app, "ks-native-stepper-readout"), "6");
        assert_eq!(subtree_text(&app, "ks-styled-stepper-readout"), "6 / 10");
        assert!(status_text(&app).contains("stepper=6 stepper_commits=1"));
    }
    {
        let mut batch = EventBatchBuf::new();
        batch.push_stepper_commit(SurfaceId::ROOT, st_id, TimestampUs(100_000), 42.0);
        assert!(app.dispatch_events(batch.as_validated()));
        app.commit_to(FrameId(10), &mut headless).unwrap();
        let store = app.surface().store();
        assert_eq!(store.try_row::<StepperTable>(st_id).unwrap().value(), 10.0);
        assert!(status_text(&app).contains("stepper=10 stepper_commits=2"));
    }

    // Reverse sync: styled decrement (10 -> 9), wraps toggle, styled increment past max wraps to 0.
    press_test_id(&mut app, &mut headless, "ks-styled-stepper-dec", 11);
    assert_eq!(
        app.surface()
            .store()
            .try_row::<StepperTable>(st_id)
            .unwrap()
            .value(),
        9.0
    );
    press_test_id(&mut app, &mut headless, "ks-styled-stepper-inc", 12);
    assert_eq!(
        app.surface()
            .store()
            .try_row::<StepperTable>(st_id)
            .unwrap()
            .value(),
        10.0
    );
    press_test_id(&mut app, &mut headless, "ks-styled-stepper-wraps-toggle", 13);
    assert!(
        app.surface()
            .store()
            .try_row::<StepperTable>(st_id)
            .unwrap()
            .wraps()
    );
    press_test_id(&mut app, &mut headless, "ks-styled-stepper-inc", 14);
    assert_eq!(
        app.surface()
            .store()
            .try_row::<StepperTable>(st_id)
            .unwrap()
            .value(),
        0.0
    );
    assert!(status_text(&app).contains("stepper=0 "));
}
