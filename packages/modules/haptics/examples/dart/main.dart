import 'package:nativeview_haptics_dart/nativeview_haptics_dart.dart';

/// Demonstrates calling [HapticsClient] from Dart using an in-process provider.
void main() {
  // Register an in-memory provider for standalone execution; Flutter apps register the platform adapter at startup.
  final recorder = RecordingHapticsAdapter()..registerDefault();

  // #region quickstart
  final haptics = HapticsClient();

  haptics.prepare(HapticStyle.impactMedium);
  haptics.impact(ImpactStyle.medium);
  haptics.notification(NotificationHaptic.success);
  haptics.selection();
  haptics.interaction(InteractionHaptic.toggleOn);
  // #endregion quickstart

  assert(recorder.log.length == 5);
  print('Dart HapticsClient example passed (${recorder.log.length} events)');
}
