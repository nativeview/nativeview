// region: stream
use nativeview_sensors::{DirectSensorsClient, SensorAvailability, SensorKind};

fn start_attitude_stream(client: &DirectSensorsClient) -> Option<u32> {
    if client.availability(SensorKind::Attitude).ok()? != SensorAvailability::Available {
        return None;
    }
    client.subscribe(SensorKind::Attitude, 20).ok()
}
// endregion: stream

fn main() {
    if let Some(client) = DirectSensorsClient::new()
        && let Some(sub_id) = start_attitude_stream(&client)
    {
        let _ = client.unsubscribe(sub_id);
    }
}
