/// Observe attitude quaternion samples with automatic unsubscribe on dispose.
library;

import 'dart:async';
import 'package:flutter/foundation.dart';
import 'package:nativeview_sensors_dart/web.dart';
export 'package:nativeview_sensors_dart/web.dart';

final class AttitudeStream extends ValueNotifier<AttitudeSample?> {
  AttitudeStream(this.client, {int intervalMs = 20}) : super(null) {
    _subId = client.subscribe(SensorKind.attitude, intervalMs);
    _events = client.attitude.listen((event) {
      if (event.subscriptionId == _subId) value = event.sample;
    });
  }

  final SensorsClient client;
  late final int _subId;
  late final StreamSubscription<SensorsAttitudeEvent> _events;
  bool _disposed = false;

  @override
  void dispose() {
    if (!_disposed) {
      _disposed = true;
      unawaited(_events.cancel());
      try {
        client.unsubscribe(_subId);
      } catch (_) {}
    }
    super.dispose();
  }
}
