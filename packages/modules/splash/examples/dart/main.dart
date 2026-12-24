import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_splash_dart/web.dart';

SplashState runQuickstart() {
  // #region quickstart
  final splash = SplashClient();
  splash.preventAutoHide();
  if (splash.metrics().visible) {
    splash.hideValue(
      const SplashExit(kind: SplashExitKind.fade, durationMs: NvSplashPolicy.defaultExitDurationMs, scaleX1000: 1000),
    );
  }
  final state = splash.state();
  // #endregion quickstart
  return state;
}

void main() {
  final adapter = InMemorySplashAdapter();
  adapter.registerDefault();
  try {
    final state = runQuickstart();
    if (!adapter.autoHidePrevented || state != SplashState.hidden) {
      throw StateError('expected prevented + hidden, got $state');
    }
    print('Dart SplashClient example passed: $state');
  } finally {
    NvServiceRegistry.clear();
  }
}
