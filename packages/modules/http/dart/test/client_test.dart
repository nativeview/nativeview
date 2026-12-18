import 'dart:convert';
import 'dart:ffi' as ffi;
import 'dart:io' hide HttpRequest;
import 'dart:io' as io show HttpRequest;
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_http_dart/nativeview_http_dart.dart';
import 'package:test/test.dart';

typedef _RegisterHttpServiceNative = ffi.Pointer<ffi.Void> Function(
  ffi.Pointer<ffi.Void>,
  ffi.Pointer<ffi.Void>,
  ffi.Uint8,
);
typedef _RegisterHttpServiceDart = ffi.Pointer<ffi.Void> Function(
  ffi.Pointer<ffi.Void>,
  ffi.Pointer<ffi.Void>,
  int,
);
typedef _UnregisterHttpServiceNative = ffi.Void Function(
  ffi.Pointer<ffi.Void>,
  ffi.Pointer<ffi.Void>,
);
typedef _UnregisterHttpServiceDart = void Function(
  ffi.Pointer<ffi.Void>,
  ffi.Pointer<ffi.Void>,
);

String? _findRepoRoot() {
  for (var dir = Directory.current.absolute; dir.parent.path != dir.path; dir = dir.parent) {
    if (File('${dir.path}/Cargo.lock').existsSync()) {
      return dir.path;
    }
  }
  return null;
}

String _dylibName(String stem) =>
    Platform.isWindows ? '$stem.dll' : Platform.isMacOS ? 'lib$stem.dylib' : 'lib$stem.so';

void main() {
  final repoRoot = _findRepoRoot();
  final rtPath = Platform.environment['NV_RUNTIME_LIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nv_runtime')}' : null);
  final httpLibPath = Platform.environment['NV_HTTP_DYLIB'] ??
      (repoRoot != null ? '$repoRoot/packages/modules/http/cxx/ffi/target/debug/${_dylibName('nv_http_ffi')}' : null);
  final liveReady = rtPath != null &&
      File(rtPath).existsSync() &&
      httpLibPath != null &&
      File(httpLibPath).existsSync();

  test(
    'HttpClient.transport(NvRuntimeRouterTransport) executes live GET/POST against local HttpServer via libnv_runtime',
    () async {
      final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
      server.listen((io.HttpRequest req) async {
        if (req.uri.path == '/hello') {
          req.response
            ..statusCode = HttpStatus.ok
            ..headers.set('X-Test-Server', 'dart-loopback')
            ..write('hello-from-dart-http-server');
        } else if (req.uri.path == '/echo' && req.method == 'POST') {
          final body = await utf8.decoder.bind(req).join();
          req.response
            ..statusCode = HttpStatus.ok
            ..write('echo:$body');
        } else {
          req.response
            ..statusCode = HttpStatus.notFound
            ..write('missing');
        }
        await req.response.close();
      });

      final rtLib = ffi.DynamicLibrary.open(rtPath!);
      final httpLib = ffi.DynamicLibrary.open(httpLibPath!);
      final api = RuntimeApi.open(rtPath);
      final session = RuntimeSession(api, width: 390, height: 844, scaleFactor: 2);

      final regOpsSym = rtLib.lookup<ffi.Void>('nv_runtime_register_host_ops');
      final unregOpsSym = rtLib.lookup<ffi.Void>('nv_runtime_unregister_host_ops');
      final regBridgeSym = rtLib.lookup<ffi.Void>('nv_runtime_register_wire_bridge');
      final regHttp = httpLib
          .lookupFunction<_RegisterHttpServiceNative, _RegisterHttpServiceDart>(
              'nv_http_runtime_service_register');
      final unregHttp = httpLib
          .lookupFunction<_UnregisterHttpServiceNative, _UnregisterHttpServiceDart>(
              'nv_http_runtime_service_unregister');

      final svcHandle = regHttp(regOpsSym, regBridgeSym, 1);
      expect(svcHandle, isNot(ffi.nullptr));
      final router = NvRuntimeRouterTransport(api, session.rawHandle);
      final client = HttpClient.transport(router);

      try {
        final getResp = await client.send(HttpRequest(
          method: HttpMethod.getValue,
          url: 'http://127.0.0.1:${server.port}/hello',
          headers: const <HttpHeader>[HttpHeader(name: 'X-Caller', value: 'dart')],
          body: Uint8List(0),
          timeoutMs: 5000,
          maxResponseBytes: 65536,
          followRedirects: true,
        ));
        expect(getResp.status, 200);
        expect(utf8.decode(getResp.body), 'hello-from-dart-http-server');
        expect(
          getResp.headers.any((h) => h.name.toLowerCase() == 'x-test-server' && h.value == 'dart-loopback'),
          isTrue,
        );

        final postResp = await client.send(HttpRequest(
          method: HttpMethod.post,
          url: 'http://127.0.0.1:${server.port}/echo',
          headers: const <HttpHeader>[HttpHeader(name: 'Content-Type', value: 'text/plain')],
          body: Uint8List.fromList(utf8.encode('dart-payload')),
          timeoutMs: 5000,
          maxResponseBytes: 65536,
          followRedirects: false,
        ));
        expect(postResp.status, 200);
        expect(utf8.decode(postResp.body), 'echo:dart-payload');

        final notFound = await client.send(HttpRequest(
          method: HttpMethod.getValue,
          url: 'http://127.0.0.1:${server.port}/nope',
          headers: const <HttpHeader>[],
          body: Uint8List(0),
          timeoutMs: 5000,
          maxResponseBytes: 65536,
          followRedirects: false,
        ));
        expect(notFound.status, 404);

        await expectLater(
          client.send(HttpRequest(
            method: HttpMethod.getValue,
            url: 'file:///etc/passwd',
            headers: const <HttpHeader>[],
            body: Uint8List(0),
            timeoutMs: 5000,
            maxResponseBytes: 65536,
            followRedirects: false,
          )),
          throwsA(isA<DirectException>()),
        );
      } finally {
        router.dispose();
        unregHttp(unregOpsSym, svcHandle);
        session.dispose();
        await server.close(force: true);
      }
    },
    skip: liveReady
        ? false
        : 'build nativeview-runtime-cdylib and http/cxx/ffi to run live libnv_runtime test',
  );
}
