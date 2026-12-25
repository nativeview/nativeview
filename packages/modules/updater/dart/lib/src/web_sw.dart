/// Flutter Web Service Worker updater bridge using `dart:js_interop`.
library;

import 'dart:js_interop';
import 'dart:js_interop_unsafe';

@JS('navigator.serviceWorker')
external JSObject? get _serviceWorkerContainer;

@JS('window.location.reload')
external void _windowReload();

/// Triggers Service Worker `update()` and posts `{ type: 'NV_SKIP_WAITING' }` on Flutter Web.
abstract final class WebServiceWorkerUpdater {
  static Future<bool> checkForUpdate() async {
    final container = _serviceWorkerContainer;
    if (container == null) return false;
    final promise = container.callMethod<JSPromise<JSAny?>>('getRegistration'.toJS);
    final reg = (await promise.toDart) as JSObject?;
    if (reg == null) return false;
    await reg.callMethod<JSPromise<JSAny?>>('update'.toJS).toDart;
    return reg['waiting'] != null;
  }

  static Future<bool> applyWaitingUpdate() async {
    final container = _serviceWorkerContainer;
    if (container == null) return false;
    final reg = (await container.callMethod<JSPromise<JSAny?>>('getRegistration'.toJS).toDart) as JSObject?;
    final waiting = reg?['waiting'] as JSObject?;
    if (waiting == null) return false;
    var reloaded = false;
    final onControllerChange = ((JSAny? _) {
      if (reloaded) return;
      reloaded = true;
      _windowReload();
    }).toJS;
    final opts = JSObject()..['once'] = true.toJS;
    container.callMethod<JSAny?>(
      'addEventListener'.toJS,
      'controllerchange'.toJS,
      onControllerChange,
      opts,
    );
    final msg = JSObject()..['type'] = 'NV_SKIP_WAITING'.toJS;
    waiting.callMethod<JSAny?>('postMessage'.toJS, msg);
    return true;
  }
}
