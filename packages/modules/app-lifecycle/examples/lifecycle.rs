// region: state
use nativeview_app_lifecycle::{AppLifecycleBackend, MemoryAppLifecycle};

fn read_lifecycle_state(host: &MemoryAppLifecycle) -> Option<(nativeview_app_lifecycle::AppState, nativeview_app_lifecycle::VisibilityState)> {
    let snap = host.state().ok()?;
    Some((snap.state, snap.visibility))
}
// endregion: state

fn main() {
    let host = MemoryAppLifecycle::new();
    let _ = read_lifecycle_state(&host);
}
