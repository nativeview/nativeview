/// Shared helpers and type aliases for the Flutter Direct-FFI OS module adapters.
library;

import 'dart:async';
import 'dart:ui' as ui;

import 'package:flutter/services.dart' as services;
import 'package:flutter/widgets.dart';
import 'package:nativeview_system_env_dart/nativeview_system_env_dart.dart' as sys_env;

/// Disambiguated alias for `nativeview_system_env_dart`'s `TextDirection` (avoids colliding with `dart:ui.TextDirection`).
typedef NvSystemTextDirection = sys_env.TextDirection;

/// Signature for observing asynchronous platform-channel errors without leaking unhandled zone exceptions.
typedef DirectAdapterAsyncErrorHandler = void Function(Object error, StackTrace stackTrace);

/// Returns `true` iff Flutter's [services.ServicesBinding] is currently initialized.
bool isFlutterServicesBindingInitialized() {
  try {
    services.ServicesBinding.instance;
    return true;
  } on Object catch (_) {
    return false;
  }
}

/// Returns `true` iff Flutter's [WidgetsBinding] is currently initialized.
bool isFlutterWidgetsBindingInitialized() {
  try {
    WidgetsBinding.instance;
    return true;
  } on Object catch (_) {
    return false;
  }
}

/// Converts a Flutter [ui.Color] into canonical `0xRRGGBBAA` accent format for [sys_env.RawThemeSnapshot].
int accentColorToRgba(ui.Color color) {
  final argb = color.toARGB32();
  return sys_env.packAccentRgba(
    (argb >> 16) & 0xFF,
    (argb >> 8) & 0xFF,
    argb & 0xFF,
    (argb >> 24) & 0xFF,
  );
}

/// Tracks an asynchronous fire-and-forget platform-channel call until completion so tests and
/// teardown can await all pending calls cleanly without leaking unhandled zone exceptions.
void trackPendingAdapterOp(
  Set<Future<void>> pending,
  Future<void> op,
  DirectAdapterAsyncErrorHandler? onError,
) {
  late final Future<void> tracked;
  tracked = op.then<void>(
    (_) {
      pending.remove(tracked);
    },
    onError: (Object err, StackTrace st) {
      pending.remove(tracked);
      onError?.call(err, st);
    },
  );
  pending.add(tracked);
  unawaited(tracked);
}

/// Awaits every currently tracked asynchronous platform-channel call until [pending] is empty.
Future<void> drainPendingAdapterOps(Set<Future<void>> pending) async {
  while (pending.isNotEmpty) {
    await Future.wait<void>(List<Future<void>>.of(pending));
  }
}
