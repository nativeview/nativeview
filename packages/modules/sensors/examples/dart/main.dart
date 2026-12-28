import 'package:nativeview_sensors_dart/web.dart';

void main() {
  // #region stream
  final client = SensorsClient();
  if (client.availability(SensorKind.attitude) == SensorAvailability.available) {
    final subId = client.subscribe(SensorKind.attitude, 20);
    client.unsubscribe(subId);
  }
  // #endregion stream
}
