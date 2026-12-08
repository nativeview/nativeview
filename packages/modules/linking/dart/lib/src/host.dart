/// Dart Direct-First Hybrid FFI Linking host leaf (`HybridLinkingHost`) wiring the web-safe
/// contract queue (`adapter.dart`) to native `DirectEventHub` `url_received` wake-ups.
library;

import 'dart:ffi' as ffi;

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_host/ffi.dart';

import 'adapter.dart';
import 'linking_hybrid.generated.dart';

/// Dart Direct-FFI [HybridLinkingHost]: outgoing URLs through a [LinkingPlatformAdapter], incoming
/// deep links through the contract [PendingUrlQueue] (queue, then payload-free `url_received`).
final class DartLinkingHost extends HybridLinkingHost {
  DartLinkingHost({LinkingPlatformAdapter? adapter, this.eventEmitter})
      : _adapter = adapter ?? const UnsupportedLinkingAdapter();

  LinkingPlatformAdapter _adapter;
  final _pending = PendingUrlQueue();
  NvDirectEventSink? _eventSink;

  /// Optional test hook intercepting outgoing `url_received` wake-ups before native emission.
  int Function(NvSurfaceToken target)? eventEmitter;

  LinkingPlatformAdapter get adapter => _adapter;

  set adapter(LinkingPlatformAdapter value) {
    _adapter = value;
  }

  /// Attaches a `DirectEventHub` push sink (e.g. `api.directEventSink`).
  void attachEventSink(NvDirectEventSink sink) {
    _eventSink = sink;
  }

  /// Detaches the active push sink so later incoming URLs will not call a closed/torn-down sink.
  void detachEventSink() {
    _eventSink = null;
  }

  @override
  void openUrl(NvSurfaceToken surface, String url) {
    _adapter.openUrl(validateLinkingUrl(url, denyDangerousSchemes: true));
  }

  @override
  bool canOpenUrl(NvSurfaceToken surface, String url) {
    final uri = validateLinkingUrl(url);
    final scheme = uri.scheme.toLowerCase();
    final trimmed = contractValidateLinkingUrl(url)!;
    final colon = trimmed.indexOf(':');
    if (scheme.length < 2 ||
        deniedLinkingSchemes.contains(scheme) ||
        (colon > 0 && hasBackslashBeforeQueryOrFragment(trimmed, colon))) {
      return false;
    }
    return _adapter.canOpenUrl(uri);
  }

  @override
  String? takePendingUrl(NvSurfaceToken surface) => _pending.take(surface.surfaceId);

  /// Queues an incoming deep link for [target]'s surface (default: broadcast), then wakes every
  /// surface (routing lives in the queue; a surface without matching entries drains nothing).
  /// Returns `ModStatus.invalidArg` (nothing queued) for a URL the contract rejects.
  int handleIncomingUrl(String url, {NvSurfaceToken? target}) {
    if (!_pending.enqueue(url, target?.surfaceId ?? 0)) return ModStatus.invalidArg.code;
    return _wake();
  }

  /// Replays a launch deep link (e.g. Flutter's cold-start route): queued unless the identical
  /// entry is still undrained, so a re-attached runtime never sees it twice.
  int deliverLaunchUrl(String url, {NvSurfaceToken? target}) {
    if (!_pending.enqueueLaunch(url, target?.surfaceId ?? 0)) return ModStatus.invalidArg.code;
    return _wake();
  }

  /// Drops a destroyed surface's targeted deep links.
  void discardSurface(int surfaceId) => _pending.discard(surfaceId);

  int _wake() {
    final broadcast = nvSurfaceToken();
    final hook = eventEmitter;
    if (hook != null) return hook(broadcast);
    final sink = _eventSink;
    if (sink == null || sink.emitFn == ffi.nullptr) return ModStatus.ok.code;
    return emitLinkingUrlReceived(sink, broadcast, const LinkingUrlReceivedEvent());
  }

  /// Alias of [handleIncomingUrl] matching Flutter deep-link callback naming (`onUrlOpened`).
  int onUrlOpened(String url, {NvSurfaceToken? target}) => handleIncomingUrl(url, target: target);
}
