/// Dart Direct-First Hybrid FFI Linking host leaf (`HybridLinkingHost`) backed by
/// `libnv_runtime`'s single-source Rust `nv_linking_queue_*` C ABI (falling back to the
/// vector-checked [WebLinkingHost] when no native runtime library is attached) and wired to
/// native `DirectEventHub` `url_received` wake-ups.
library;

import 'dart:convert' show utf8;
import 'dart:ffi' as ffi;

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_host/ffi.dart';

import 'adapter.dart';
import 'linking_hybrid.generated.dart';
import 'nv_deep_link_policy.generated.dart';

typedef _QueueCreateNative = ffi.Pointer<ffi.Void> Function();
typedef _QueueCreateDart = ffi.Pointer<ffi.Void> Function();
typedef _QueueDestroyNative = ffi.Void Function(ffi.Pointer<ffi.Void> queue);
typedef _QueueDestroyDart = void Function(ffi.Pointer<ffi.Void> queue);
typedef _QueueEnqueueNative = ffi.Uint8 Function(
  ffi.Pointer<ffi.Void> queue,
  ffi.Uint32 targetSurfaceId,
  ffi.Pointer<ffi.Uint8> urlPtr,
  ffi.Size urlLen,
  ffi.Uint8 isLaunch,
);
typedef _QueueEnqueueDart = int Function(
  ffi.Pointer<ffi.Void> queue,
  int targetSurfaceId,
  ffi.Pointer<ffi.Uint8> urlPtr,
  int urlLen,
  int isLaunch,
);
typedef _QueueTakeNative = ffi.Uint8 Function(
  ffi.Pointer<ffi.Void> queue,
  ffi.Uint32 surfaceId,
  ffi.Pointer<ffi.Uint8> outBuf,
  ffi.Size outCap,
  ffi.Pointer<ffi.Size> outLen,
);
typedef _QueueTakeDart = int Function(
  ffi.Pointer<ffi.Void> queue,
  int surfaceId,
  ffi.Pointer<ffi.Uint8> outBuf,
  int outCap,
  ffi.Pointer<ffi.Size> outLen,
);
typedef _QueueDiscardNative = ffi.Void Function(ffi.Pointer<ffi.Void> queue, ffi.Uint32 surfaceId);
typedef _QueueDiscardDart = void Function(ffi.Pointer<ffi.Void> queue, int surfaceId);

final class _NativeLinkingQueue implements ffi.Finalizable {
  _NativeLinkingQueue._(
    this._handle,
    this._enqueue,
    this._take,
    this._discardSurface,
    this._destroy,
    ffi.Pointer<ffi.NativeFunction<_QueueDestroyNative>> destroyPtr,
  ) : _finalizer = ffi.NativeFinalizer(destroyPtr.cast()) {
    _finalizer.attach(this, _handle, detach: this);
  }

  static _NativeLinkingQueue? tryCreate(ffi.DynamicLibrary library) {
    if (!library.providesSymbol('nv_linking_queue_create') ||
        !library.providesSymbol('nv_linking_queue_destroy') ||
        !library.providesSymbol('nv_linking_queue_enqueue') ||
        !library.providesSymbol('nv_linking_queue_take') ||
        !library.providesSymbol('nv_linking_queue_discard_surface')) {
      return null;
    }
    final create = library.lookupFunction<_QueueCreateNative, _QueueCreateDart>('nv_linking_queue_create');
    final destroyPtr = library.lookup<ffi.NativeFunction<_QueueDestroyNative>>('nv_linking_queue_destroy');
    final destroy = destroyPtr.asFunction<_QueueDestroyDart>();
    final enqueue = library.lookupFunction<_QueueEnqueueNative, _QueueEnqueueDart>('nv_linking_queue_enqueue');
    final take = library.lookupFunction<_QueueTakeNative, _QueueTakeDart>('nv_linking_queue_take');
    final discard = library.lookupFunction<_QueueDiscardNative, _QueueDiscardDart>('nv_linking_queue_discard_surface');
    final handle = create();
    if (handle == ffi.nullptr) return null;
    return _NativeLinkingQueue._(handle, enqueue, take, discard, destroy, destroyPtr);
  }

  final ffi.Pointer<ffi.Void> _handle;
  final _QueueEnqueueDart _enqueue;
  final _QueueTakeDart _take;
  final _QueueDiscardDart _discardSurface;
  final _QueueDestroyDart _destroy;
  final ffi.NativeFinalizer _finalizer;
  bool _disposed = false;

  bool enqueue(String raw, int target, {required bool isLaunch}) {
    if (_disposed) return false;
    try {
      return HybridArena.using<bool>((arena) {
        final s = arena.strSlice(raw);
        return _enqueue(_handle, target, s.ptr, s.len, isLaunch ? 1 : 0) != 0;
      });
    } on BinCodecException {
      return false;
    }
  }

  String? take(int surfaceId) {
    if (_disposed) return null;
    final cap = NvDeepLinkPolicy.maxUrlBytes;
    return HybridArena.using<String?>((arena) {
      final outBuf = arena.allocBytes(cap, align: 1);
      final outLen = arena.allocBytes(ffi.sizeOf<ffi.Size>(), align: 8).cast<ffi.Size>();
      if (_take(_handle, surfaceId, outBuf, cap, outLen) == 0) return null;
      return utf8.decode(outBuf.asTypedList(outLen.value));
    }, initialChunkBytes: cap + 64);
  }

  void discard(int surfaceId) {
    if (_disposed) return;
    _discardSurface(_handle, surfaceId);
  }

  void dispose() {
    if (_disposed) return;
    _disposed = true;
    _finalizer.detach(this);
    _destroy(_handle);
  }
}

/// Dart Direct-FFI [HybridLinkingHost]: outgoing URLs through a [LinkingPlatformAdapter], incoming
/// deep links through `libnv_runtime`'s Rust `nv_linking_queue_*` when attached (or [WebLinkingHost]
/// otherwise), then payload-free `url_received`.
final class DartLinkingHost extends HybridLinkingHost {
  DartLinkingHost({
    LinkingPlatformAdapter? adapter,
    this.eventEmitter,
    ffi.DynamicLibrary? runtimeLibrary,
  }) : _fallback = WebLinkingHost(adapter: adapter ?? const UnsupportedLinkingAdapter()) {
    if (runtimeLibrary != null) attachRuntime(runtimeLibrary);
  }

  final WebLinkingHost _fallback;
  _NativeLinkingQueue? _nativeQueue;
  NvDirectEventSink? _eventSink;

  /// Optional test hook intercepting outgoing `url_received` wake-ups before native emission.
  int Function(NvSurfaceToken target)? eventEmitter;

  LinkingPlatformAdapter get adapter => _fallback.adapter;

  set adapter(LinkingPlatformAdapter value) {
    _fallback.adapter = value;
  }

  /// Binds this host's incoming deep-link queue to `libnv_runtime`'s Rust `nv_linking_queue_*`
  /// symbols when available in [library]. Safe to call repeatedly.
  bool attachRuntime(ffi.DynamicLibrary library) {
    if (_nativeQueue != null) return true;
    _nativeQueue = _NativeLinkingQueue.tryCreate(library);
    return _nativeQueue != null;
  }

  /// Releases the native `NvLinkingQueue` handle, if one was bound via [attachRuntime].
  void dispose() {
    final q = _nativeQueue;
    _nativeQueue = null;
    q?.dispose();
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
  void openUrl(NvSurfaceToken surface, String url) => _fallback.openUrl(url);

  @override
  bool canOpenUrl(NvSurfaceToken surface, String url) => _fallback.canOpenUrl(url);

  @override
  String? takePendingUrl(NvSurfaceToken surface) {
    final pre = _fallback.takePendingUrl(surface.surfaceId);
    if (pre != null) return pre;
    return _nativeQueue?.take(surface.surfaceId);
  }

  /// Queues an incoming deep link for [target]'s surface (default: broadcast), then wakes every
  /// surface (routing lives in the queue; a surface without matching entries drains nothing).
  /// Returns `ModStatus.invalidArg` (nothing queued) for a URL the contract rejects.
  int handleIncomingUrl(String url, {NvSurfaceToken? target}) {
    final sid = target?.surfaceId ?? 0;
    final accepted = _nativeQueue != null
        ? _nativeQueue!.enqueue(url, sid, isLaunch: false)
        : _fallback.handleIncomingUrl(url, targetSurfaceId: sid);
    if (!accepted) return ModStatus.invalidArg.code;
    return _wake();
  }

  /// Replays a launch deep link (e.g. Flutter's cold-start route): queued unless the identical
  /// entry is still undrained, so a re-attached runtime never sees it twice.
  int deliverLaunchUrl(String url, {NvSurfaceToken? target}) {
    final sid = target?.surfaceId ?? 0;
    final accepted = _nativeQueue != null
        ? _nativeQueue!.enqueue(url, sid, isLaunch: true)
        : _fallback.deliverLaunchUrl(url, targetSurfaceId: sid);
    if (!accepted) return ModStatus.invalidArg.code;
    return _wake();
  }

  /// Drops a destroyed surface's targeted deep links.
  void discardSurface(int surfaceId) {
    _fallback.discardSurface(surfaceId);
    _nativeQueue?.discard(surfaceId);
  }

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
