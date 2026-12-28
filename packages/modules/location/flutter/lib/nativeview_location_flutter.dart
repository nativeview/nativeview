/// Observe location fixes with automatic watch cleanup on dispose.
library;

import 'dart:async';
import 'package:flutter/foundation.dart';
import 'package:nativeview_location_dart/web.dart';
export 'package:nativeview_location_dart/web.dart';

final class LocationWatcher extends ValueNotifier<LocationFix?> {
  LocationWatcher(this.client, WatchConfig config) : super(null) {
    _watchId = client.startWatch(config);
    _events = client.position.listen((event) {
      if (event.watchId == _watchId) value = event.fix;
    });
  }

  final LocationClient client;
  late final int _watchId;
  late final StreamSubscription<LocationPositionEvent> _events;
  bool _disposed = false;

  @override
  void dispose() {
    if (!_disposed) {
      _disposed = true;
      unawaited(_events.cancel());
      try {
        client.stopWatch(_watchId);
      } catch (_) {}
    }
    super.dispose();
  }
}
