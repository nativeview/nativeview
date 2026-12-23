import 'dart:convert';
import 'dart:io' hide HttpRequest;
import 'dart:io' as io show HttpRequest;
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_http_dart/ffi.dart';
import 'package:test/test.dart';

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
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nativeview_http')}' : null);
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

      final api = RuntimeApi.open(rtPath!);
      // Opening `libnativeview_http` dynamically links `libnv_runtime` and auto-registers on load.
      final httpMod = HttpModule.load(httpLibPath!);
      httpMod.setAllowLoopback(true);
      final session = RuntimeSession(api, width: 390, height: 844, scaleFactor: 2);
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
          sessionId: 0,
          connectTimeoutMs: 0,
          readTimeoutMs: 0,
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
          sessionId: 0,
          connectTimeoutMs: 0,
          readTimeoutMs: 0,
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
          sessionId: 0,
          connectTimeoutMs: 0,
          readTimeoutMs: 0,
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
            sessionId: 0,
            connectTimeoutMs: 0,
            readTimeoutMs: 0,
          )),
          throwsA(isA<DirectException>()),
        );
      } finally {
        router.dispose();
        httpMod.unregister();
        session.dispose();
        await server.close(force: true);
      }
    },
    skip: liveReady
        ? false
        : 'run `cargo xtask module build http` to run live libnv_runtime test',
  );
}
