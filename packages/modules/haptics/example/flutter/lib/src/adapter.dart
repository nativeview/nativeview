/// Flutter [HapticsPlatformAdapter] bridging `nativeview_haptics_dart` onto Flutter [HapticFeedback].
library;

import 'dart:async' show unawaited;

import 'package:flutter/services.dart' show HapticFeedback;
import 'package:nativeview_haptics_dart/nativeview_haptics_dart.dart';

/// Platform adapter mapping `HapticsSpec` methods onto Flutter's [HapticFeedback] channel.
final class FlutterHapticsAdapter implements HapticsPlatformAdapter {
  const FlutterHapticsAdapter();

  @override
  void impact(ImpactStyle style) {
    switch (style) {
      case ImpactStyle.light:
      case ImpactStyle.soft:
        unawaited(HapticFeedback.lightImpact());
      case ImpactStyle.medium:
        unawaited(HapticFeedback.mediumImpact());
      case ImpactStyle.heavy:
      case ImpactStyle.rigid:
        unawaited(HapticFeedback.heavyImpact());
    }
  }

  @override
  void notification(NotificationHaptic kind) {
    switch (kind) {
      case NotificationHaptic.success:
        unawaited(HapticFeedback.lightImpact());
      case NotificationHaptic.warning:
        unawaited(HapticFeedback.mediumImpact());
      case NotificationHaptic.error:
        unawaited(HapticFeedback.heavyImpact());
    }
  }

  @override
  void selection() {
    unawaited(HapticFeedback.selectionClick());
  }

  @override
  void interaction(InteractionHaptic kind) {
    switch (kind) {
      case InteractionHaptic.toggleOn:
        unawaited(HapticFeedback.mediumImpact());
      case InteractionHaptic.toggleOff:
        unawaited(HapticFeedback.lightImpact());
      case InteractionHaptic.longPress:
        unawaited(HapticFeedback.vibrate());
    }
  }

  @override
  void prepare(HapticStyle style) {
    // Flutter's HapticFeedback platform channel dispatches directly to the engine without
    // a separate warm-up call; treat prepare as a successful no-op.
  }
}
