/// Observe microphone RMS levels with a ValueNotifier.
library;

import 'dart:async';
import 'package:flutter/foundation.dart';
import 'package:nativeview_audio_dart/web.dart';
export 'package:nativeview_audio_dart/web.dart';

final class CaptureMeterMonitor extends ValueNotifier<MeterReading?> {
  CaptureMeterMonitor(AudioClient client) : super(null) {
    _sub = client.captureMeter.listen((event) => value = event.reading);
  }

  late final StreamSubscription<AudioCaptureMeterEvent> _sub;

  @override
  void dispose() {
    unawaited(_sub.cancel());
    super.dispose();
  }
}
