//! [`WindowStateLatch`] latching, dedup, replay and batch ingestion.

use super::*;
use crate::host::{
    encode_host_environment, NV_HOST_TOOLKIT_APPKIT, NV_HOST_TOOLKIT_SKIA,
    NV_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS, NV_KEYBOARD_INSET_FLAG_VISIBLE,
};

fn env(toolkit: u32, keys: &[u64]) -> Vec<u8> {
    let mut out = Vec::new();
    encode_host_environment(toolkit, keys, &mut out);
    out
}

/// `(event id, payload)` of every record `drain_into` / `write_current_into` produced.
fn records(builder: &NvHostEventBatchBuilder) -> Vec<(u32, Vec<u8>)> {
    NvHostEventBatchRef::parse(builder.as_bytes())
        .expect("valid batch")
        .iter()
        .map(|r| (r.method_or_event_or_channel, r.payload.to_vec()))
        .collect()
}

#[test]
fn host_environment_is_latched_deduplicated_and_replayed_first_on_attach() {
    let latch = WindowStateLatch::new();
    let appkit = env(NV_HOST_TOOLKIT_APPKIT, &[7, 3]);
    let push = |p: &[u8]| latch.try_intercept(SERVICE_WINDOW, NV_EVENT_WINDOW_HOST_ENVIRONMENT, p);
    assert_eq!(push(&appkit), LatchIntercept::Updated);
    assert_eq!(push(&appkit), LatchIntercept::Unchanged);

    // Malformed payloads never replace the latched value.
    assert_eq!(push(&appkit[..appkit.len() - 1]), LatchIntercept::IgnoredInvalid);
    assert_eq!(push(&[]), LatchIntercept::IgnoredInvalid);
    let mut too_many = env(NV_HOST_TOOLKIT_APPKIT, &[]);
    too_many[4..8].copy_from_slice(&(NV_HOST_ENVIRONMENT_MAX_TABLES + 1).to_le_bytes());
    assert_eq!(push(&too_many), LatchIntercept::IgnoredInvalid);

    let mut safe = [0u8; SAFE_AREA_LEN];
    safe[0..4].copy_from_slice(&44.0f32.to_le_bytes());
    assert_eq!(
        latch.try_intercept(SERVICE_WINDOW, NV_EVENT_WINDOW_SAFE_AREA_INSETS, &safe),
        LatchIntercept::Updated
    );

    let mut b = NvHostEventBatchBuilder::new();
    assert_eq!(latch.drain_into(&mut b), 2);
    let first = records(&b);
    assert_eq!(first[0], (NV_EVENT_WINDOW_HOST_ENVIRONMENT, appkit.clone()));
    assert_eq!(first[1].0, NV_EVENT_WINDOW_SAFE_AREA_INSETS);
    b.clear();
    assert_eq!(latch.drain_into(&mut b), 0, "drained state is not resent");

    // A newly attached app gets the current environment again, still first.
    assert!(latch.rearm());
    b.clear();
    assert_eq!(latch.drain_into(&mut b), 2);
    assert_eq!(records(&b)[0], (NV_EVENT_WINDOW_HOST_ENVIRONMENT, appkit));

    // A different environment replaces it in place (the max-size payload fits inline).
    let keys: Vec<u64> = (0..u64::from(NV_HOST_ENVIRONMENT_MAX_TABLES)).collect();
    let skia = env(NV_HOST_TOOLKIT_SKIA, &keys);
    assert_eq!(push(&skia), LatchIntercept::Updated);
    b.clear();
    assert_eq!(latch.drain_into(&mut b), 1);
    assert_eq!(records(&b), vec![(NV_EVENT_WINDOW_HOST_ENVIRONMENT, skia.clone())]);

    // The snapshot for a guest prepared before attach holds everything, dirty or not.
    b.clear();
    latch.write_current_into(&mut b);
    let snapshot = records(&b);
    assert_eq!(snapshot.len(), 2);
    assert_eq!(snapshot[0], (NV_EVENT_WINDOW_HOST_ENVIRONMENT, skia));
    b.clear();
    assert_eq!(latch.drain_into(&mut b), 0, "the snapshot leaves dirty flags alone");

    latch.clear();
    b.clear();
    latch.write_current_into(&mut b);
    assert!(b.is_empty());
    assert!(!latch.rearm());
}

#[test]
fn empty_frame_keyboard_show_normalizes_to_hide_in_latch() {
    let latch = WindowStateLatch::new();
    let mut open = [0u8; KEYBOARD_LEN];
    open[0..4].copy_from_slice(&320.0f32.to_le_bytes());
    open[4..6].copy_from_slice(&250u16.to_le_bytes());
    open[6..8].copy_from_slice(
        &((NV_KEYBOARD_INSET_FLAG_VISIBLE | NV_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS) as u16)
            .to_le_bytes(),
    );
    assert_eq!(
        latch.try_intercept(SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS, &open),
        LatchIntercept::Updated
    );

    // Show payload with height=0 and VISIBLE bit set must transition to hide (`VISIBLE` cleared).
    let mut empty_show = [0u8; KEYBOARD_LEN];
    empty_show[0..4].copy_from_slice(&0.0f32.to_le_bytes());
    empty_show[4..6].copy_from_slice(&250u16.to_le_bytes());
    empty_show[6..8].copy_from_slice(
        &((NV_KEYBOARD_INSET_FLAG_VISIBLE | NV_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS) as u16)
            .to_le_bytes(),
    );
    assert_eq!(
        latch.try_intercept(SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS, &empty_show),
        LatchIntercept::Updated
    );
    let latched = latch.state.lock().unwrap().keyboard.expect("latched");
    assert_eq!(latched.height, 0.0);
    assert_eq!(latched.flags.bits(), NV_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS as u16);
    // Subsequent explicit hide deduplicates identically.
    let mut explicit_hide = empty_show;
    explicit_hide[6..8].copy_from_slice(&(NV_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS as u16).to_le_bytes());
    assert_eq!(
        latch.try_intercept(SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS, &explicit_hide),
        LatchIntercept::Unchanged
    );
    // `DidHide` settle event with animation_duration_ms=0 and identical (height, flags) deduplicates.
    let mut did_hide = explicit_hide;
    did_hide[4..6].copy_from_slice(&0u16.to_le_bytes());
    assert_eq!(
        latch.try_intercept(SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS, &did_hide),
        LatchIntercept::Unchanged
    );
    // `WillShow(320, 250)` followed by `DidShow(320, 0)` deduplicates cleanly.
    assert_eq!(
        latch.try_intercept(SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS, &open),
        LatchIntercept::Updated
    );
    let mut did_show = open;
    did_show[4..6].copy_from_slice(&0u16.to_le_bytes());
    assert_eq!(
        latch.try_intercept(SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS, &did_show),
        LatchIntercept::Unchanged
    );
}

#[test]
fn ingest_batch_latches_window_state_pushes_and_ignores_everything_else() {
    use crate::host::{HostServiceId, SERVICE_CHANNEL};

    let latch = WindowStateLatch::new();
    let appkit = env(NV_HOST_TOOLKIT_APPKIT, &[1, 2]);
    let mut safe = [0u8; SAFE_AREA_LEN];
    safe[0..4].copy_from_slice(&47.0f32.to_le_bytes());
    let mut batch = NvHostEventBatchBuilder::new();
    batch.push_push(SERVICE_CHANNEL, 9, b"not window state").unwrap();
    batch.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_SAFE_AREA_INSETS, &safe).unwrap();
    batch.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_HOST_ENVIRONMENT, &appkit).unwrap();
    batch.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_HOST_ENVIRONMENT, &appkit[..3]).unwrap();
    assert!(latch.ingest_batch(batch.as_bytes()));
    assert!(!latch.ingest_batch(batch.as_bytes()), "an identical batch changes nothing");
    assert!(!latch.ingest_batch(&[]), "an empty batch is ignored");
    assert!(!latch.ingest_batch(b"NVHB garbage"), "a malformed batch is ignored");

    let mut out = NvHostEventBatchBuilder::new();
    assert_eq!(latch.drain_into(&mut out), 2);
    assert_eq!(
        records(&out),
        vec![
            (NV_EVENT_WINDOW_HOST_ENVIRONMENT, appkit.clone()),
            (NV_EVENT_WINDOW_SAFE_AREA_INSETS, safe.to_vec()),
        ],
        "only window state, environment first, the malformed environment dropped"
    );
    for rec in NvHostEventBatchRef::parse(out.as_bytes()).unwrap().iter() {
        assert_eq!(rec.service_id, HostServiceId(SERVICE_WINDOW));
        assert_eq!(rec.kind, NvHostEventKind::Push);
    }

    // A changed environment in a later batch is latched; the unchanged insets are not resent.
    let skia = env(NV_HOST_TOOLKIT_SKIA, &[1]);
    let mut next = NvHostEventBatchBuilder::new();
    next.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_SAFE_AREA_INSETS, &safe).unwrap();
    next.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_HOST_ENVIRONMENT, &skia).unwrap();
    assert!(latch.ingest_batch(next.as_bytes()));
    out.clear();
    assert_eq!(latch.drain_into(&mut out), 1);
    assert_eq!(records(&out), vec![(NV_EVENT_WINDOW_HOST_ENVIRONMENT, skia)]);
}

#[test]
fn reduced_motion_is_latched_normalized_and_replayed_on_attach() {
    let latch = WindowStateLatch::new();
    let push = |v: u32| latch.try_intercept(SERVICE_WINDOW, NV_EVENT_WINDOW_REDUCED_MOTION, &v.to_le_bytes());
    assert_eq!(push(1), LatchIntercept::Updated);
    assert_eq!(push(7), LatchIntercept::Unchanged, "any non-zero value means reduce");
    assert_eq!(
        latch.try_intercept(SERVICE_WINDOW, NV_EVENT_WINDOW_REDUCED_MOTION, &[1]),
        LatchIntercept::IgnoredInvalid
    );
    let mut b = NvHostEventBatchBuilder::new();
    assert_eq!(latch.drain_into(&mut b), 1);
    assert_eq!(records(&b), vec![(NV_EVENT_WINDOW_REDUCED_MOTION, 1u32.to_le_bytes().to_vec())]);
    b.clear();
    assert_eq!(latch.drain_into(&mut b), 0);
    assert!(latch.rearm());
    assert_eq!(latch.drain_into(&mut b), 1, "an attaching app learns the preference");
    b.clear();
    assert_eq!(push(0), LatchIntercept::Updated);
    assert_eq!(latch.drain_into(&mut b), 1);
    assert_eq!(records(&b), vec![(NV_EVENT_WINDOW_REDUCED_MOTION, 0u32.to_le_bytes().to_vec())]);
    latch.clear();
    assert!(!latch.rearm());
}

#[test]
fn pointer_kind_is_latched_deduped_and_replayed_on_attach() {
    let latch = WindowStateLatch::new();
    let push = |v: u32| latch.try_intercept(SERVICE_WINDOW, NV_EVENT_WINDOW_POINTER_KIND, &v.to_le_bytes());
    assert_eq!(push(1), LatchIntercept::Updated);
    assert_eq!(push(1), LatchIntercept::Unchanged);
    assert_eq!(
        latch.try_intercept(SERVICE_WINDOW, NV_EVENT_WINDOW_POINTER_KIND, &[1]),
        LatchIntercept::IgnoredInvalid
    );
    let expected = vec![(NV_EVENT_WINDOW_POINTER_KIND, 1u32.to_le_bytes().to_vec())];
    let mut b = NvHostEventBatchBuilder::new();
    assert_eq!(latch.drain_into(&mut b), 1);
    assert_eq!(records(&b), expected);
    b.clear();
    latch.write_current_into(&mut b);
    assert_eq!(records(&b), expected);
    b.clear();
    assert!(latch.rearm());
    assert_eq!(latch.drain_into(&mut b), 1, "an attaching app learns the pointer kind");
    latch.clear();
    assert!(!latch.rearm());
}

#[test]
fn display_cutout_is_latched_deduped_and_replayed_on_attach() {
    use crate::DisplayCutout;

    let latch = WindowStateLatch::new();
    let di = DisplayCutout::dynamic_island(393.0);
    let (di_buf, di_len) = di.to_le_bytes();
    let di_slice = &di_buf[..di_len];

    assert_eq!(
        latch.try_intercept(SERVICE_WINDOW, NV_EVENT_WINDOW_DISPLAY_CUTOUT, di_slice),
        LatchIntercept::Updated
    );
    assert_eq!(
        latch.try_intercept(SERVICE_WINDOW, NV_EVENT_WINDOW_DISPLAY_CUTOUT, di_slice),
        LatchIntercept::Unchanged
    );
    assert_eq!(
        latch.try_intercept(SERVICE_WINDOW, NV_EVENT_WINDOW_DISPLAY_CUTOUT, &[1, 2, 3]),
        LatchIntercept::IgnoredInvalid
    );

    let mut b = NvHostEventBatchBuilder::new();
    assert_eq!(latch.drain_into(&mut b), 1);
    assert_eq!(
        records(&b),
        vec![(NV_EVENT_WINDOW_DISPLAY_CUTOUT, di_slice.to_vec())]
    );
    b.clear();
    assert_eq!(latch.drain_into(&mut b), 0);
    assert!(latch.rearm());
    assert_eq!(latch.drain_into(&mut b), 1);
    assert_eq!(
        records(&b),
        vec![(NV_EVENT_WINDOW_DISPLAY_CUTOUT, di_slice.to_vec())]
    );

    let notch = DisplayCutout::iphone_notch(390.0);
    let (n_buf, n_len) = notch.to_le_bytes();
    assert_eq!(
        latch.try_intercept(SERVICE_WINDOW, NV_EVENT_WINDOW_DISPLAY_CUTOUT, &n_buf[..n_len]),
        LatchIntercept::Updated
    );
    b.clear();
    assert_eq!(latch.drain_into(&mut b), 1);
    assert_eq!(
        records(&b),
        vec![(NV_EVENT_WINDOW_DISPLAY_CUTOUT, n_buf[..n_len].to_vec())]
    );
    latch.clear();
    assert!(!latch.rearm());
}

#[test]
fn insets_are_cleaned_once_for_every_host() {
    let latch = WindowStateLatch::new();
    let push = |event, payload: &[u8]| latch.try_intercept(SERVICE_WINDOW, event, payload);
    let safe = |v: [f32; 4]| v.map(f32::to_le_bytes).concat();
    let dirty = safe([59.0, -4.0, f32::INFINITY, f32::NAN]);
    assert_eq!(push(NV_EVENT_WINDOW_SAFE_AREA_INSETS, &dirty), LatchIntercept::Updated);
    // The clean spelling of the same insets is the same state.
    let clean = safe([59.0, 0.0, 0.0, 0.0]);
    assert_eq!(push(NV_EVENT_WINDOW_SAFE_AREA_INSETS, &clean), LatchIntercept::Unchanged);

    let keyboard = |h: f32, ms: u16, flags: u16| {
        [&h.to_le_bytes()[..], &ms.to_le_bytes(), &flags.to_le_bytes()].concat()
    };
    let visible = NV_KEYBOARD_INSET_FLAG_VISIBLE as u16;
    for h in [f32::NAN, f32::NEG_INFINITY, f32::INFINITY, -1.0, 0.0] {
        latch.clear();
        assert_eq!(push(NV_EVENT_WINDOW_KEYBOARD_INSETS, &keyboard(h, 9, visible | 0x8000)), LatchIntercept::Updated);
        let mut b = NvHostEventBatchBuilder::new();
        assert_eq!(latch.drain_into(&mut b), 1);
        assert_eq!(records(&b), vec![(NV_EVENT_WINDOW_KEYBOARD_INSETS, keyboard(0.0, 9, 0))], "height {h}");
    }
    // A drag reports every height; a resting keyboard whose duration changes is not a repeat.
    for h in [336.0, 200.5, 200.25, 336.0] {
        assert_eq!(push(NV_EVENT_WINDOW_KEYBOARD_INSETS, &keyboard(h, 0, visible)), LatchIntercept::Updated);
    }
    assert_eq!(push(NV_EVENT_WINDOW_KEYBOARD_INSETS, &keyboard(336.0, 250, visible)), LatchIntercept::Updated);
    for (event, len) in [
        (NV_EVENT_WINDOW_KEYBOARD_INSETS, 7),
        (NV_EVENT_WINDOW_SAFE_AREA_INSETS, 17),
        (NV_EVENT_WINDOW_DISPLAY_CUTOUT_REPORT, 143),
        (NV_EVENT_WINDOW_DISPLAY_CUTOUT_REPORT, 145),
    ] {
        assert_eq!(push(event, &vec![0; len]), LatchIntercept::IgnoredInvalid);
    }
}

#[test]
fn a_cutout_report_reaches_the_app_as_a_canonical_cutout() {
    use crate::{
        DisplayCutout, DisplayCutoutSource, NvDisplayCutoutReport, NV_DISPLAY_CUTOUT_REPORT_BYTES,
    };
    use nativeview_codec::{NvEncode, SliceWriter};

    let latch = WindowStateLatch::new();
    let report = NvDisplayCutoutReport {
        safe_top: 59.0,
        safe_bottom: 34.0,
        window_width: 393.0,
        window_height: 852.0,
        surface_width: 393.0,
        surface_height: 852.0,
        source: DisplayCutoutSource::Iphone as u8,
        ..NvDisplayCutoutReport::default()
    };
    let mut payload = [0u8; NV_DISPLAY_CUTOUT_REPORT_BYTES as usize];
    report.encode(&mut SliceWriter::new(&mut payload)).unwrap();
    let push = |event, p: &[u8]| latch.try_intercept(SERVICE_WINDOW, event, p);
    assert_eq!(push(NV_EVENT_WINDOW_DISPLAY_CUTOUT_REPORT, &payload), LatchIntercept::Updated);
    let (canonical, len) = DisplayCutout::dynamic_island(393.0).to_le_bytes();
    let mut b = NvHostEventBatchBuilder::new();
    assert_eq!(latch.drain_into(&mut b), 1);
    assert_eq!(records(&b), vec![(NV_EVENT_WINDOW_DISPLAY_CUTOUT, canonical[..len].to_vec())]);
    // A paired server latches the canonical record its client forwards: no second report needed.
    assert_eq!(push(NV_EVENT_WINDOW_DISPLAY_CUTOUT, &canonical[..len]), LatchIntercept::Unchanged);
}

#[test]
fn display_corners_is_latched_validated_deduped_and_replayed() {
    let latch = WindowStateLatch::new();
    assert_eq!(latch.display_corners(), DisplayCornerRadii::ZERO);

    let push = |p: &[u8]| latch.try_intercept(SERVICE_WINDOW, NV_EVENT_WINDOW_DISPLAY_CORNERS, p);
    let corners = DisplayCornerRadii::uniform(55.0, true);
    let raw = corners.to_le_bytes();

    // Wrong length and continuous > 1 are rejected without mutating state.
    assert_eq!(push(&raw[..16]), LatchIntercept::IgnoredInvalid);
    assert_eq!(push(&[0u8; 21]), LatchIntercept::IgnoredInvalid);
    let mut bad_cont = raw;
    bad_cont[16..20].copy_from_slice(&2u32.to_le_bytes());
    assert_eq!(push(&bad_cont), LatchIntercept::IgnoredInvalid);
    assert_eq!(latch.display_corners(), DisplayCornerRadii::ZERO);

    // Valid push updates latch and deduplicates cleanly.
    assert_eq!(push(&raw), LatchIntercept::Updated);
    assert_eq!(push(&raw), LatchIntercept::Unchanged);
    assert_eq!(latch.display_corners(), corners);

    // Non-finite/negative/-0.0 inputs sanitize and dedup against clean form.
    let mut dirty = [0u8; 20];
    dirty[0..4].copy_from_slice(&f32::NAN.to_le_bytes());
    dirty[4..8].copy_from_slice(&(-4.0f32).to_le_bytes());
    dirty[8..12].copy_from_slice(&f32::INFINITY.to_le_bytes());
    dirty[12..16].copy_from_slice(&(-0.0f32).to_le_bytes());
    dirty[16..20].copy_from_slice(&0u32.to_le_bytes());
    assert_eq!(push(&dirty), LatchIntercept::Updated);
    assert_eq!(latch.display_corners(), DisplayCornerRadii::ZERO);
    assert_eq!(push(&DisplayCornerRadii::ZERO.to_le_bytes()), LatchIntercept::Unchanged);

    // Drain, snapshot, rearm, and clear.
    assert_eq!(push(&raw), LatchIntercept::Updated);
    let mut b = NvHostEventBatchBuilder::new();
    assert_eq!(latch.drain_into(&mut b), 1);
    assert_eq!(records(&b), vec![(NV_EVENT_WINDOW_DISPLAY_CORNERS, raw.to_vec())]);
    b.clear();
    assert_eq!(latch.drain_into(&mut b), 0);
    latch.write_current_into(&mut b);
    assert_eq!(records(&b), vec![(NV_EVENT_WINDOW_DISPLAY_CORNERS, raw.to_vec())]);
    b.clear();
    assert!(latch.rearm());
    assert_eq!(latch.drain_into(&mut b), 1);
    latch.clear();
    assert_eq!(latch.display_corners(), DisplayCornerRadii::ZERO);
    assert!(!latch.rearm());
}

#[test]
fn appearance_preferences_are_latched_validated_deduped_and_replayed() {
    let latch = WindowStateLatch::new();
    let push = |ev, p: &[u8]| latch.try_intercept(SERVICE_WINDOW, ev, p);

    // ColorScheme rejects invalid discriminants (0, 3) and wrong lengths without mutating state.
    for bad in [&[][..], &[1, 0, 0][..], &[1, 0, 0, 0, 0][..], &0u32.to_le_bytes()[..], &3u32.to_le_bytes()[..]] {
        assert_eq!(push(NV_EVENT_WINDOW_COLOR_SCHEME, bad), LatchIntercept::IgnoredInvalid);
    }
    let light = u32::from(ColorScheme::Light as u8).to_le_bytes();
    let dark = u32::from(ColorScheme::Dark as u8).to_le_bytes();
    assert_eq!(push(NV_EVENT_WINDOW_COLOR_SCHEME, &dark), LatchIntercept::Updated);
    assert_eq!(push(NV_EVENT_WINDOW_COLOR_SCHEME, &dark), LatchIntercept::Unchanged);
    assert_eq!(push(NV_EVENT_WINDOW_COLOR_SCHEME, &light), LatchIntercept::Updated);

    // HighContrast and Printing reject bad lengths and normalize any non-zero u32 to 1.
    for ev in [NV_EVENT_WINDOW_HIGH_CONTRAST, NV_EVENT_WINDOW_PRINTING] {
        assert_eq!(push(ev, &[]), LatchIntercept::IgnoredInvalid);
        assert_eq!(push(ev, &[1, 0, 0]), LatchIntercept::IgnoredInvalid);
        assert_eq!(push(ev, &[1, 0, 0, 0, 0]), LatchIntercept::IgnoredInvalid);
        assert_eq!(push(ev, &7u32.to_le_bytes()), LatchIntercept::Updated);
        assert_eq!(push(ev, &1u32.to_le_bytes()), LatchIntercept::Unchanged);
        assert_eq!(push(ev, &0u32.to_le_bytes()), LatchIntercept::Updated);
        assert_eq!(push(ev, &0u32.to_le_bytes()), LatchIntercept::Unchanged);
        assert_eq!(push(ev, &1u32.to_le_bytes()), LatchIntercept::Updated);
    }

    let expected = vec![
        (NV_EVENT_WINDOW_COLOR_SCHEME, light.to_vec()),
        (NV_EVENT_WINDOW_HIGH_CONTRAST, 1u32.to_le_bytes().to_vec()),
        (NV_EVENT_WINDOW_PRINTING, 1u32.to_le_bytes().to_vec()),
    ];
    let mut b = NvHostEventBatchBuilder::new();
    assert_eq!(latch.drain_into(&mut b), 3);
    assert_eq!(records(&b), expected);
    b.clear();
    assert_eq!(latch.drain_into(&mut b), 0);
    latch.write_current_into(&mut b);
    assert_eq!(records(&b), expected);
    b.clear();
    assert!(latch.rearm());
    assert_eq!(latch.drain_into(&mut b), 3);
    assert_eq!(records(&b), expected);
    latch.clear();
    b.clear();
    latch.write_current_into(&mut b);
    assert!(b.is_empty());
    assert!(!latch.rearm());
}

#[test]
fn text_scale_is_latched_clamped_deduped_and_replayed() {
    let latch = WindowStateLatch::new();
    let push = |p: &[u8]| latch.try_intercept(SERVICE_WINDOW, NV_EVENT_WINDOW_TEXT_SCALE, p);

    for bad in [
        &[][..],
        &[1, 0, 0][..],
        &[1, 0, 0, 0, 0][..],
        &0.0f32.to_le_bytes()[..],
        &(-1.2f32).to_le_bytes()[..],
        &f32::NAN.to_le_bytes()[..],
        &f32::INFINITY.to_le_bytes()[..],
        &f32::NEG_INFINITY.to_le_bytes()[..],
    ] {
        assert_eq!(push(bad), LatchIntercept::IgnoredInvalid);
    }

    assert_eq!(push(&0.2f32.to_le_bytes()), LatchIntercept::Updated);
    assert_eq!(push(&0.5f32.to_le_bytes()), LatchIntercept::Unchanged);
    assert_eq!(push(&5.0f32.to_le_bytes()), LatchIntercept::Updated);
    assert_eq!(push(&3.5f32.to_le_bytes()), LatchIntercept::Unchanged);
    assert_eq!(push(&1.35f32.to_le_bytes()), LatchIntercept::Updated);
    assert_eq!(push(&1.35f32.to_le_bytes()), LatchIntercept::Unchanged);
    // Junk never overwrites a previously latched scale.
    assert_eq!(push(&f32::NAN.to_le_bytes()), LatchIntercept::IgnoredInvalid);

    let expected = vec![(NV_EVENT_WINDOW_TEXT_SCALE, 1.35f32.to_le_bytes().to_vec())];
    let mut b = NvHostEventBatchBuilder::new();
    assert_eq!(latch.drain_into(&mut b), 1);
    assert_eq!(records(&b), expected);
    b.clear();
    assert_eq!(latch.drain_into(&mut b), 0);
    latch.write_current_into(&mut b);
    assert_eq!(records(&b), expected);
    b.clear();
    assert!(latch.rearm());
    assert_eq!(latch.drain_into(&mut b), 1);
    assert_eq!(records(&b), expected);
    latch.clear();
    assert!(!latch.rearm());
}
