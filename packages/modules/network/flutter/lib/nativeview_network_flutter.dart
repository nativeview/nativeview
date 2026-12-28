/// Observe the host's default route with a ValueListenableBuilder.
library;

import 'dart:async';
import 'package:flutter/foundation.dart';
import 'package:nativeview_network_dart/web.dart';
export 'package:nativeview_network_dart/web.dart';

final class NetworkMonitor extends ValueNotifier<NetworkStatus> {
  NetworkMonitor(NetworkClient client) : super(client.status()) {
    _events = client.changed.listen((event) => value = event.snapshot);
    value = client.status();
  }

  late final StreamSubscription<NetworkChangedEvent> _events;
  @override
  void dispose() {
    unawaited(_events.cancel());
    super.dispose();
  }
}
