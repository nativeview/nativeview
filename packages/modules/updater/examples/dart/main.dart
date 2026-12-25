import 'dart:async';
import 'package:nativeview_updater/nativeview_updater.dart';

// #region quickstart
Future<void> runUpdateCycle(UpdaterClient updater) async {
  // Confirm the current release booted cleanly.
  updater.markHealthy();

  final update = await updater.check(
    const UpdateCheckOptions(
      channel: 'stable',
      force: false,
      includeOta: true,
      includeNative: true,
      allowPrerelease: false,
    ),
  );
  if (update == null) return;

  await updater.download(update.updateId);
  await updater.apply(update.updateId, ApplyMode.onNextRestart);
}
// #endregion quickstart

// #region events
StreamSubscription<UpdateProgress> watchUpdateEvents(UpdaterClient updater) {
  updater.slotRolledBack.listen((item) {
    print('Rolled back to ${item.slot.slotName}: ${item.reason}');
  });

  return updater.progressStream.listen((p) {
    print('Downloading ${p.updateId}: ${p.bytesDownloaded} bytes');
  });
}
// #endregion events
