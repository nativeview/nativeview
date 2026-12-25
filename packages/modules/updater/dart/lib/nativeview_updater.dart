/// NativeView Direct-First Hybrid FFI Updater client for Dart and Flutter.
///
/// Re-exports the generated `UpdaterClient` (with `Stream<UpdateProgress>` and
/// `Stream<UpdateStateEvent>`), dynamic `UpdaterModule` loader, and conditional Flutter Web
/// Service Worker updater (`WebServiceWorkerUpdater` via `dart.library.js_interop`).
library;

import 'src/updater_hybrid.generated.dart';

export 'src/module.dart';
export 'src/updater_hybrid.generated.dart';
export 'src/web_sw_stub.dart' if (dart.library.js_interop) 'src/web_sw.dart';

/// Ergonomic typed streams unwrapping generated updater event envelopes.
extension UpdaterClientStreams on UpdaterClient {
  /// Broadcast stream of throttled [UpdateProgress] snapshots.
  Stream<UpdateProgress> get progressStream => updateProgress.map((e) => e.progress);

  /// Broadcast stream of [UpdateStateEvent] lifecycle transitions.
  Stream<UpdateStateEvent> get stateStream => updateStateChanged.map((e) => e.event);
}
