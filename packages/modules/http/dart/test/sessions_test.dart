import 'dart:async';
import 'dart:convert';
import 'dart:io' hide HttpRequest;
import 'dart:io' as io show HttpRequest;
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_http_dart/nativeview_http_dart.dart';
import 'package:test/test.dart';

import 'support/live.dart';

const _timeout = Duration(seconds: 10);

final _file = Uint8List.fromList(List.generate(60000, (i) => i % 251));

HttpSessionConfig _config({HttpProxyConfig proxy = const HttpProxyConfigDirect()}) =>
    HttpSessionConfig(
      engine: HttpEngine.hardenedRust,
      ssrfPolicy: HttpSsrfPolicy.allowLoopback,
      schemePolicy: HttpSchemePolicy.httpAndHttps,
      tls: const HttpTlsConfig(
        minVersion: HttpTlsVersion.tls12,
        maxVersion: HttpTlsVersion.tls13,
        spkiSha256Pins: [],
        extraCaPem: [],
      ),
      proxy: proxy,
      cache: const HttpCacheConfig(
        policy: HttpCachePolicy.useProtocol,
        memoryCapacityBytes: 1 << 20,
        diskCapacityBytes: 0,
      ),
      cookies: const HttpCookieConfig(mode: HttpCookieMode.ephemeral),
      constraints: const HttpNetworkConstraints(
        allowsCellular: true,
        allowsExpensive: true,
        allowsConstrained: true,
        waitsForConnectivity: false,
      ),
      redirectPolicy: const HttpRedirectPolicyFollow(maxHops: 5),
      defaultHeaders: const [HttpHeader(name: 'X-Session', value: 'dart')],
      tracePropagation: HttpTracePropagation.disabled,
    );

Matcher _throwsStatus(ModStatus status) =>
    throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', status.code));

/// Sends half of a plain download and then waits for [release]; a range is served in full.
Future<void> _serveFile(io.HttpRequest req, Future<void> release) async {
  final res = req.response;
  final range = req.headers.value('range');
  final start = range == null ? 0 : int.parse(range.substring(6, range.length - 1));
  res.headers.set('ETag', '"v1"');
  res.contentLength = _file.length - start;
  if (range != null) {
    res
      ..statusCode = HttpStatus.partialContent
      ..headers.set('Content-Range', 'bytes $start-${_file.length - 1}/${_file.length}')
      ..add(Uint8List.sublistView(_file, start));
  } else {
    final half = _file.length ~/ 2;
    res.add(Uint8List.sublistView(_file, 0, half));
    await res.flush();
    await release;
    res.add(Uint8List.sublistView(_file, half));
  }
  await res.close();
}

void main() {
  group('native module', skip: skipUnlessBuilt, () {
    late HttpServer server;
    late LiveClient live;
    late HttpClient client;
    late String base;
    var cacheableHits = 0;
    late Completer<void> release;
    late Completer<String> beacon;

    setUp(() async {
      cacheableHits = 0;
      release = Completer();
      beacon = Completer();
      server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
      base = 'http://127.0.0.1:${server.port}';
      server.listen((req) async {
        final res = req.response;
        try {
          switch (req.uri.path) {
            case '/file':
              return await _serveFile(req, release.future);
            case '/cacheable':
              cacheableHits += 1;
              res.headers.set('Cache-Control', 'max-age=60');
              res.write('cached');
            case '/upload':
              res.write('got:${await utf8.decoder.bind(req).join()}');
            case '/beacon':
              beacon.complete(await utf8.decoder.bind(req).join());
            case '/login':
              res.headers.add('Set-Cookie', 'sid=YWJj==; Path=/');
            default:
              res.write('${req.headers.value('cookie')}|${req.headers.value('x-session')}');
          }
          await res.close();
        } on Exception {
          // The client went away, as several tests intend.
        }
      });
      live = LiveClient.open();
      client = live.client;
    });

    tearDown(() async {
      if (!release.isCompleted) release.complete();
      live.close();
      await server.close(force: true);
    });

    test('sessions keep cookies and cache to themselves and refuse what they cannot do', () async {
      final caps = client.capabilities();
      expect(caps.streamingResponse && caps.pauseResume && caps.cookieJar, isTrue);

      final a = client.createSession(_config());
      final b = client.createSession(_config());
      await client.sendWithSession(a, request('$base/login'));
      Future<String> whoami(int session) async =>
          utf8.decode((await client.sendWithSession(session, request('$base/me'))).body);
      expect(await whoami(a), 'sid=YWJj==|dart');
      expect(await whoami(b), 'null|dart');
      expect(client.getCookies(a, base).single.value, 'YWJj==');
      client.setCookie(
        b,
        base,
        const HttpCookie(
          name: 'own',
          value: '1',
          secure: false,
          httpOnly: false,
          sameSite: HttpCookieSameSite.lax,
        ),
      );
      expect(await whoami(b), 'own=1|dart');
      client.clearCookies(b);
      expect(client.getCookies(b, base), isEmpty);

      for (final session in [a, a, b]) {
        final cached = await client.sendWithSession(session, request('$base/cacheable'));
        expect(utf8.decode(cached.body), 'cached');
      }
      expect(cacheableHits, 2);
      client.clearCache(a);
      final fresh = await client.sendWithSession(a, request('$base/cacheable'));
      expect(cacheableHits, 3);
      expect(fresh.metrics!.fromCache, isFalse);

      client.closeSession(a);
      await expectLater(
        client.sendWithSession(a, request(base)),
        _throwsStatus(ModStatus.notFound),
      );
      expect(() => client.closeSession(0), _throwsStatus(ModStatus.invalidArg));
      const proxy = HttpProxyConfigManual(url: 'http://proxy.test:8080', bypassHosts: []);
      expect(
        () => client.createSession(_config(proxy: proxy)),
        _throwsStatus(ModStatus.unsupported),
      );
    });

    test('a stream delivers no more than the granted credits', () async {
      final chunks = BytesBuilder();
      final heads = <int, int>{};
      final closed = Completer<int>();
      final firstCredits = Completer<void>();
      late final int stream;
      final subscriptions = [
        client.responseHead.listen((e) => heads[e.streamId] = e.head.status),
        client.streamChunk.listen((e) {
          chunks.add(e.chunk);
          if (chunks.length >= 1000 && !firstCredits.isCompleted) firstCredits.complete();
        }),
        client.streamClosed.listen((e) {
          if (e.streamId == stream) closed.complete(e.status);
        }),
      ];
      stream = client.openStream(0, request('$base/file'), 1000);
      await firstCredits.future.timeout(_timeout);
      // Far more has arrived on the socket by now.
      await Future<void>.delayed(const Duration(milliseconds: 300));
      expect(heads[stream], 200);
      expect(chunks.length, 1000);
      release.complete();
      client.grantReadCredits(stream, _file.length);
      expect(await closed.future.timeout(_timeout), ModStatus.ok.code);
      expect(chunks.takeBytes(), _file);
      // The end may cross a grant or a cancellation on its way, so neither is an error.
      client.grantReadCredits(stream, 1);
      client.cancelStream(stream);
      expect(() => client.grantReadCredits(1 << 40, 1), _throwsStatus(ModStatus.notFound));
      expect(() => client.cancelStream(1 << 40), _throwsStatus(ModStatus.notFound));
      for (final s in subscriptions) {
        await s.cancel();
      }
    });

    test('a pushed body arrives in order and a cancelled stream reports it', () async {
      final text = StringBuffer();
      final closed = StreamController<HttpStreamClosedEvent>();
      final subscriptions = [
        client.streamChunk.listen((e) => text.write(utf8.decode(e.chunk))),
        client.streamClosed.listen(closed.add),
      ];
      final ends = StreamIterator(closed.stream);
      final push = client.openStream(
        0,
        request('$base/upload', method: HttpMethod.post, bodySource: const HttpBodySourceStream()),
        1 << 20,
      );
      for (var i = 0; i < 20; i += 1) {
        await client.writeStreamChunk(push, utf8.encode('$i,'), i == 19);
      }
      expect(await ends.moveNext().timeout(_timeout), isTrue);
      expect(ends.current.status, ModStatus.ok.code);
      expect(text.toString(), 'got:${List.generate(20, (i) => '$i,').join()}');

      final slow = client.openStream(0, request('$base/file'), 1);
      client.cancelStream(slow);
      expect(await ends.moveNext().timeout(_timeout), isTrue);
      expect((ends.current.streamId, ends.current.status), (slow, ModStatus.cancelled.code));
      for (final s in subscriptions) {
        await s.cancel();
      }
      await ends.cancel();
    });

    test('a download pauses, resumes with a range, and lands atomically', () async {
      final dir = await Directory.systemTemp.createTemp('nv_http_dart');
      final dest = File('${dir.path}/file.bin');
      final states = StreamController<TransferStateEvent>.broadcast();
      final started = Completer<void>();
      final subscriptions = [
        client.transferState.listen((e) => states.add(e.event)),
        client.transferProgress.listen((e) {
          if (e.progress.bytesTransferred > 0 && !started.isCompleted) started.complete();
        }),
      ];
      final id = client.startDownload(
        0,
        DownloadRequest(
          url: '$base/file',
          method: HttpMethod.getValue,
          headers: const [],
          destPath: dest.path,
          conflictPolicy: HttpConflictPolicy.failIfExists,
          mode: const HttpTransferModeForeground(),
          timeoutMs: 0,
        ),
      );
      await started.future.timeout(_timeout);
      final token = await client.pauseTransfer(id);
      expect(token, isNotNull);
      expect(client.listTransfers(0).single.state, HttpTransferState.paused);
      expect(dest.existsSync(), isFalse);

      final completed = states.stream.firstWhere((e) => e.state == HttpTransferState.completed);
      client.resumeTransfer(
        0,
        ResumeTransferRequest(
          transferId: id,
          resumeToken: token!,
          conflictPolicy: HttpConflictPolicy.failIfExists,
          headers: const [],
          mode: const HttpTransferModeForeground(),
          timeoutMs: 0,
        ),
      );
      expect((await completed.timeout(_timeout)).statusCode, 206);
      expect(dest.readAsBytesSync(), _file);
      expect(dir.listSync(), hasLength(1));
      for (final s in subscriptions) {
        await s.cancel();
      }
      await states.close();
      await dir.delete(recursive: true);
    });

    test('beacons are delivered and limited in size', () async {
      expect(
        client.sendBeacon(0, request('$base/beacon', method: HttpMethod.post, body: [65])),
        isTrue,
      );
      expect(await beacon.future.timeout(_timeout), 'A');
      expect(
        () => client.sendBeacon(0, request(base, method: HttpMethod.post, body: Uint8List(70000))),
        _throwsStatus(ModStatus.invalidArg),
      );
    });
  });
}
