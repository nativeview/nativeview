// region: watch
use nativeview_location::{Accuracy, AuthorizationStatus, DirectLocationClient, WatchConfig};

fn start_balanced_watch(client: &DirectLocationClient) -> Option<u32> {
    if client.authorization_status().ok()? != AuthorizationStatus::Granted {
        return None;
    }
    client
        .start_watch(WatchConfig {
            distance_filter_m: 25.0,
            min_interval_ms: 1_000,
            timeout_ms: 10_000,
            accuracy: Accuracy::Balanced,
            ..Default::default()
        })
        .ok()
}
// endregion: watch

fn main() {
    if let Some(client) = DirectLocationClient::new()
        && let Some(watch_id) = start_balanced_watch(&client)
    {
        let _ = client.stop_watch(watch_id);
    }
}
