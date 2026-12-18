/// Flutter plugin entry point registering the lazy default [FlutterClipboardAdapter] factory on
/// [NvServiceRegistry].
library;

import 'package:nativeview_clipboard_dart/web.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'adapter.dart';

/// Invoked automatically by Flutter's generated plugin registrant before `main()`, so
/// `ClipboardClient()` works in any fresh Flutter app with zero manual setup.
abstract final class NvClipboardFlutterPlugin {
  static void registerWith() {
    NvServiceRegistry.registerDefaultProviderFactory(
      ClipboardDirectConstants.serviceId,
      () => FlutterClipboardAdapter().toLocalProvider(),
    );
  }
}
