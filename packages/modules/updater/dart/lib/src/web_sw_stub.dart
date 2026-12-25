/// Non-web stub for Flutter Web Service Worker updater operations.
library;

/// Platform-neutral stub on native targets (always returns `false`).
abstract final class WebServiceWorkerUpdater {
  static Future<bool> checkForUpdate() async => false;
  static Future<bool> applyWaitingUpdate() async => false;
}
