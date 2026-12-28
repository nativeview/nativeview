import 'package:nativeview_location_dart/web.dart';

void main() {
  // #region watch
  final client = LocationClient();
  if (client.authorizationStatus() == AuthorizationStatus.granted) {
    final watchId = client.startWatch(WatchConfig(
      distanceFilterM: 25.0,
      minIntervalMs: 1000,
      timeoutMs: 10000,
      accuracy: Accuracy.balanced,
      reserved0: 0,
      reserved1: 0,
      reserved2: 0,
      reserved3: 0,
    ));
    client.stopWatch(watchId);
  }
  // #endregion watch
}
