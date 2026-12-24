//! [`WindowStateLatch`] latching, dedup, replay and batch ingestion.

use super::*;
use crate::host::{
    encode_host_environment, NV_HOST_TOOLKIT_APPKIT, NV_HOST_TOOLKIT_SKIA,
    NV_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS,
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
    assert_eq!(f32::from_le_bytes(latched[0..4].try_into().unwrap()), 0.0);
    assert_eq!(
        u16::from_le_bytes(latched[6..8].try_into().unwrap()),
        NV_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS as u16
    );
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
