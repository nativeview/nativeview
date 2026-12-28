/// Observe drag-out session progress and start native OS drag-out sessions in Flutter.
library;

import 'dart:async';
import 'package:flutter/foundation.dart';
import 'package:nativeview_drag_out_dart/web.dart';
export 'package:nativeview_drag_out_dart/web.dart';

final class DragOutController extends ValueNotifier<DragOutSessionEvent?> {
  DragOutController(this.client) : super(null) {
    _events = client.sessionChanged.listen((event) => value = event.event);
  }

  final DragOutClient client;
  late final StreamSubscription<DragOutSessionChangedEvent> _events;

  Future<DragOutResult> startDrag(DragOutRequest request) => client.startDrag(request);

  bool cancelDrag() => client.cancelDrag();

  @override
  void dispose() {
    unawaited(_events.cancel());
    super.dispose();
  }
}
