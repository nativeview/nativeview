/// Follow one permission through prompts and visits to Settings.
library;

import 'dart:async';
import 'package:flutter/widgets.dart';
import 'package:nativeview_permissions_dart/web.dart';
export 'package:nativeview_permissions_dart/web.dart';

final class PermissionMonitor extends ValueNotifier<PermissionState?> {
  PermissionMonitor(this.client, this.permission) : super(null) {
    _lifecycle = AppLifecycleListener(onResume: refresh);
    _events = client.changed.where((event) => event.permission == permission).listen((event) {
      _generation++;
      value = event.state;
    });
    unawaited(refresh());
  }

  final PermissionsClient client;
  final Permission permission;
  late final AppLifecycleListener _lifecycle;
  late final StreamSubscription<PermissionsChangedEvent> _events;
  int _generation = 0;

  Future<void> refresh() async {
    try {
      await _apply(client.check(permission));
    } catch (error, stack) {
      FlutterError.reportError(FlutterErrorDetails(exception: error, stack: stack));
    }
  }
  Future<void> request() => _apply(client.request(permission));

  Future<void> _apply(Future<PermissionState> result) async {
    final generation = ++_generation;
    final next = await result;
    if (_generation == generation) value = next;
  }

  @override
  void dispose() {
    _generation++;
    _lifecycle.dispose();
    unawaited(_events.cancel());
    super.dispose();
  }
}
