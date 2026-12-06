//! Helpers shared by the Kitchen Sink integration test binaries.

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::RuntimeApp;
use nativeview_tables::TestIdExt;

/// Presses the node with `test_id` at its laid-out origin and commits the resulting frame.
#[allow(dead_code, reason = "not every test binary commits through `commit_to`")]
pub fn press_test_id(
    surface: &mut nativeview_app::ReactiveRuntimeApp,
    backend: &mut HeadlessBackend,
    test_id: &str,
    frame_id: u64,
) {
    dispatch_press(surface, backend, test_id, frame_id);
    surface
        .commit_to(FrameId(frame_id), backend)
        .expect("commit test press frame");
}

/// Dispatches a press on the node with `test_id` (laid out by `backend`) without committing.
pub fn dispatch_press(
    surface: &mut nativeview_app::ReactiveRuntimeApp,
    backend: &HeadlessBackend,
    test_id: &str,
    frame_id: u64,
) {
    let id = surface
        .surface()
        .store()
        .get_by_test_id(test_id)
        .expect("exactly one node with this test_id");
    let rect = backend.layout_of(id).unwrap_or_default();
    let mut batch = EventBatchBuf::new();
    batch.push_press(
        SurfaceId::ROOT,
        id,
        TimestampUs(frame_id * 16_000),
        rect.x + 2.0,
        rect.y + 2.0,
    );
    let handled = surface.dispatch_events(batch.as_validated());
    assert!(handled, "expected press on '{test_id}' to be handled");
}
