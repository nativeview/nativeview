/// Observe foreground/background lifecycle state with a ValueListenableBuilder.
library;

import 'dart:async';
import 'package:flutter/foundation.dart';
import 'package:nativeview_app_lifecycle_dart/web.dart';
export 'package:nativeview_app_lifecycle_dart/web.dart';

final class AppLifecycleMonitor extends ValueNotifier<LifecycleSnapshot> {
  AppLifecycleMonitor(this.client) : super(client.state()) {
    _events = client.stateChanged.listen((event) => value = event.snapshot);
    value = client.state();
  }

  final AppLifecycleClient client;
  late final StreamSubscription<AppLifecycleStateChangedEvent> _events;

  @override
  void dispose() {
    unawaited(_events.cancel());
    super.dispose();
  }
}
