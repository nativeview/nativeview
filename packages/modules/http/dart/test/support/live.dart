import 'dart:io' hide HttpRequest;
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_http_dart/ffi.dart';

String? _findRepoRoot() {
  for (var dir = Directory.current.absolute; dir.parent.path != dir.path; dir = dir.parent) {
    if (File('${dir.path}/Cargo.lock').existsSync()) return dir.path;
  }
  return null;
}

String? _library(String variable, String stem) {
  final root = _findRepoRoot();
  final name = Platform.isWindows
      ? '$stem.dll'
      : Platform.isMacOS
          ? 'lib$stem.dylib'
          : 'lib$stem.so';
  final path = Platform.environment[variable] ?? (root == null ? null : '$root/target/debug/$name');
  return path != null && File(path).existsSync() ? path : null;
}

final _runtimePath = _library('NV_RUNTIME_LIB', 'nv_runtime');
final _modulePath = _library('NV_HTTP_DYLIB', 'nativeview_http');

/// The `skip` value of tests that need the native module: `false` once it is built.
final Object skipUnlessBuilt = _runtimePath != null && _modulePath != null
    ? false
    : 'run `cargo xtask module build http` to run the live tests';

/// An [HttpClient] on the native module, which accepts loopback servers.
final class LiveClient {
  LiveClient._(this.client, this._router, this._module, this._session);

  factory LiveClient.open() {
    final api = RuntimeApi.open(_runtimePath!);
    // Opening `libnativeview_http` links `libnv_runtime` and registers the module.
    final module = HttpModule.load(_modulePath!)..setAllowLoopback(true);
    final session = RuntimeSession(api, width: 390, height: 844, scaleFactor: 2);
    final router = NvRuntimeRouterTransport(api, session.rawHandle);
    return LiveClient._(HttpClient.transport(router), router, module, session);
  }

  final HttpClient client;
  final NvRuntimeRouterTransport _router;
  final HttpModule _module;
  final RuntimeSession _session;

  void close() {
    _router.dispose();
    _module.unregister();
    _session.dispose();
  }
}

HttpRequest request(
  String url, {
  HttpMethod method = HttpMethod.getValue,
  List<HttpHeader> headers = const [],
  List<int> body = const [],
  HttpBodySource? bodySource,
  bool followRedirects = false,
  int timeoutMs = 5000,
}) =>
    HttpRequest(
      method: method,
      url: url,
      headers: headers,
      body: Uint8List.fromList(body),
      bodySource: bodySource,
      timeoutMs: timeoutMs,
      maxResponseBytes: 0,
      followRedirects: followRedirects,
      sessionId: 0,
      connectTimeoutMs: 0,
      readTimeoutMs: 0,
    );
