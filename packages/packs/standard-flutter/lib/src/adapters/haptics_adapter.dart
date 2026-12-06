/// Thin Flutter [HapticsPlatformAdapter] bridging `package:flutter/services.dart` [services.HapticFeedback].
library;

import 'package:flutter/services.dart' as services;
import 'package:nativeview_haptics_dart/nativeview_haptics_dart.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'common.dart';

/// Flutter [HapticsPlatformAdapter] mapping every spec variant onto [services.HapticFeedback].
final class FlutterHapticsAdapter implements HapticsPlatformAdapter {
  FlutterHapticsAdapter({this.onAsyncError});

  final DirectAdapterAsyncErrorHandler? onAsyncError;
  final Set<Future<void>> _pending = <Future<void>>{};

  /// Waits for all dispatched [services.HapticFeedback] futures to settle.
  Future<void> flushPending() => drainPendingAdapterOps(_pending);

  void _requireBinding() {
    if (!isFlutterServicesBindingInitialized()) {
      throw DirectException(
        ModStatus.unsupported.code,
        'Flutter ServicesBinding is not initialized',
      );
    }
  }

  @override
  void impact(ImpactStyle style) {
    _requireBinding();
    final op = switch (style) {
      ImpactStyle.light || ImpactStyle.soft => services.HapticFeedback.lightImpact(),
      ImpactStyle.medium => services.HapticFeedback.mediumImpact(),
      ImpactStyle.heavy || ImpactStyle.rigid => services.HapticFeedback.heavyImpact(),
    };
    trackPendingAdapterOp(_pending, op, onAsyncError);
  }

  @override
  void notification(NotificationHaptic kind) {
    _requireBinding();
    final op = switch (kind) {
      NotificationHaptic.success => services.HapticFeedback.lightImpact(),
      NotificationHaptic.warning => services.HapticFeedback.mediumImpact(),
      NotificationHaptic.error => services.HapticFeedback.vibrate(),
    };
    trackPendingAdapterOp(_pending, op, onAsyncError);
  }

  @override
  void selection() {
    _requireBinding();
    trackPendingAdapterOp(_pending, services.HapticFeedback.selectionClick(), onAsyncError);
  }

  @override
  void interaction(InteractionHaptic kind) {
    _requireBinding();
    final op = switch (kind) {
      InteractionHaptic.toggleOn => services.HapticFeedback.lightImpact(),
      InteractionHaptic.toggleOff => services.HapticFeedback.selectionClick(),
      InteractionHaptic.longPress => services.HapticFeedback.heavyImpact(),
    };
    trackPendingAdapterOp(_pending, op, onAsyncError);
  }

  @override
  void prepare(HapticStyle style) {
    _requireBinding();
  }
}
