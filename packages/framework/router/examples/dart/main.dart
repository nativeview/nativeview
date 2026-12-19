import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_router_dart/ffi.dart';

/// Minimal local wire transport for standalone example execution.
/// In apps, load `RouterModule.load(path)` and construct `RouterClient.transport(router)`.
final class _LocalRouterTransport implements NvServiceTransport {
  final List<String> _stack = <String>[];

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    if (serviceId != RouterDirectConstants.serviceId) {
      throw DirectException(ModStatus.unsupported.code, 'unknown service');
    }
    final r = WireReader(request);
    final w = WireWriter();
    switch (methodId) {
      case RouterDirectConstants.methodCreateRouter:
        final n = r.readU32();
        for (var i = 0; i < n; i++) {
          RoutePattern.decodeWire(r);
        }
        _stack
          ..clear()
          ..add(r.readStr());
        w.putU64(1);
        return w.toBytes();
      case RouterDirectConstants.methodDestroyRouter:
        return Uint8List(0);
      case RouterDirectConstants.methodPush:
        r.readU64();
        final uri = r.readStr();
        _stack.add(uri);
        RouteSnapshot(
          uri: uri,
          patternName: 'issue',
          title: 'Issue',
          params: const <RouteParam>[RouteParam(key: 'id', value: '42')],
          query: const <RouteParam>[],
          fragment: null,
          canGoBack: _stack.length > 1,
          canGoForward: false,
          depth: _stack.length,
          activeModalUri: null,
        ).encodeWire(w);
        return w.toBytes();
      case RouterDirectConstants.methodPop:
        if (_stack.length > 1) _stack.removeLast();
        RouteSnapshot(
          uri: _stack.last,
          patternName: 'home',
          title: 'Home',
          params: const <RouteParam>[],
          query: const <RouteParam>[],
          fragment: null,
          canGoBack: _stack.length > 1,
          canGoForward: true,
          depth: _stack.length,
          activeModalUri: null,
        ).encodeWire(w);
        return w.toBytes();
      default:
        throw DirectException(ModStatus.unsupported.code, 'unknown method');
    }
  }

  @override
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    NvCancelToken? cancelToken,
  }) async =>
      invokeSync(serviceId, methodId, request);

  @override
  Stream<NvRawHostEvent> events(int serviceId) => const Stream<NvRawHostEvent>.empty();
}

void main() {
  NvServiceRegistry.setDefaultTransport(_LocalRouterTransport());

  // #region quickstart
  final router = RouterClient();
  final handle = router.createRouter(
    const <RoutePattern>[
      RoutePattern(name: 'home', pattern: '/', title: 'Home'),
      RoutePattern(name: 'issue', pattern: '/issues/:id', title: 'Issue'),
    ],
    '/',
  );
  try {
    final issue = router.push(handle, '/issues/42');
    if (issue.patternName != 'issue' || !issue.canGoBack) {
      throw StateError('expected issue route');
    }

    final back = router.pop(handle);
    if (back.uri != '/') {
      throw StateError('expected root route');
    }
  } finally {
    handle.close();
  }
  // #endregion quickstart

  print('Dart RouterClient example passed');
}
