// The module guide (`docs/*.mdx`) shows the regions of this file, so they compile and run here.

import 'dart:async';
import 'dart:convert';
import 'dart:io' hide HttpRequest;
import 'dart:io' as io show HttpRequest;
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_http_dart/nativeview_http_dart.dart';
import 'package:test/test.dart';

import 'support/live.dart';

// #region quickstart
HttpRequest get(String url, {List<HttpHeader> headers = const [], int timeoutMs = 0}) => HttpRequest(
      method: HttpMethod.getValue,
      url: url,
      headers: headers,
      body: Uint8List(0),
      followRedirects: true,
      // 0 selects the default limits.
      timeoutMs: timeoutMs,
      connectTimeoutMs: 0,
      readTimeoutMs: 0,
      maxResponseBytes: 0,
      sessionId: 0,
    );

Future<String> loadProfile(HttpClient http, String url) async {
  final response = await http.send(
    get(url, headers: const [HttpHeader(name: 'Accept', value: 'application/json')], timeoutMs: 5000),
  );
  return utf8.decode(response.body);
}
// #endregion quickstart

// #region read-stream
Future<void> readLog(HttpClient http, String url, void Function(Uint8List part) show) async {
  // Without credits only the response head arrives, so nothing is missed before the listeners run.
  final stream = http.openStream(0, get(url), 0);
  final ended = http.streamClosed.firstWhere((end) => end.streamId == stream);
  final parts = http.streamChunk.where((part) => part.streamId == stream).listen((part) {
    show(part.chunk);
    http.grantReadCredits(stream, part.chunk.length);
  });
  try {
    http.grantReadCredits(stream, 64 * 1024);
    final end = await ended;
    if (end.status != 0) throw DirectException(end.status, 'the log broke off');
  } finally {
    await parts.cancel();
  }
}
// #endregion read-stream

// #region push-body
Future<void> sendNotes(HttpClient http, String url, List<String> notes) async {
  final request = HttpRequest(
    method: HttpMethod.post,
    url: url,
    headers: const [],
    body: Uint8List(0),
    bodySource: const HttpBodySourceStream(),
    followRedirects: false,
    timeoutMs: 0,
    connectTimeoutMs: 0,
    readTimeoutMs: 0,
    maxResponseBytes: 0,
    sessionId: 0,
  );
  final stream = http.openStream(0, request, 64 * 1024);
  for (final note in notes) {
    // Completes once there is room for more, so a slow connection slows the loop down.
    await http.writeStreamChunk(stream, utf8.encode(note), false);
  }
  await http.writeStreamChunk(stream, Uint8List(0), true);
}
// #endregion push-body

// #region download
class MapDownload {
  MapDownload(this.http, {this.session = 0});

  final HttpClient http;
  final int session;

  String start(String url, String path) => http.startDownload(
        session,
        DownloadRequest(
          url: url,
          method: HttpMethod.getValue,
          headers: const [],
          destPath: path,
          conflictPolicy: HttpConflictPolicy.failIfExists,
          mode: const HttpTransferModeForeground(),
          timeoutMs: 0,
        ),
      );

  Stream<TransferProgress> progress(String id) =>
      http.transferProgress.map((event) => event.progress).where((p) => p.transferId == id);

  /// Returns what [resume] needs; keep it for as long as the pause lasts.
  Future<Uint8List?> pause(String id) => http.pauseTransfer(id);

  String resume(String id, Uint8List token) => http.resumeTransfer(
        session,
        ResumeTransferRequest(
          transferId: id,
          resumeToken: token,
          conflictPolicy: HttpConflictPolicy.failIfExists,
          headers: const [],
          mode: const HttpTransferModeForeground(),
          timeoutMs: 0,
        ),
      );
}
// #endregion download

// #region session
const accountSession = HttpSessionConfig(
  engine: HttpEngine.hardenedRust,
  ssrfPolicy: HttpSsrfPolicy.blockNonGlobal,
  schemePolicy: HttpSchemePolicy.httpsOnly,
  tls: HttpTlsConfig(
    minVersion: HttpTlsVersion.tls12,
    maxVersion: HttpTlsVersion.tls13,
    spkiSha256Pins: [],
    extraCaPem: [],
  ),
  proxy: HttpProxyConfigDirect(),
  cache: HttpCacheConfig(
    policy: HttpCachePolicy.useProtocol,
    memoryCapacityBytes: 4 * 1024 * 1024,
    diskCapacityBytes: 0,
  ),
  cookies: HttpCookieConfig(mode: HttpCookieMode.ephemeral),
  constraints: HttpNetworkConstraints(
    allowsCellular: true,
    allowsExpensive: true,
    allowsConstrained: true,
    waitsForConnectivity: false,
  ),
  redirectPolicy: HttpRedirectPolicyFollow(maxHops: 5),
  defaultHeaders: [HttpHeader(name: 'Accept-Language', value: 'en')],
  tracePropagation: HttpTracePropagation.disabled,
);

void signOut(HttpClient http, int session) {
  // Cancels what is running and forgets the session's cookies and cache.
  http.closeSession(session);
}
// #endregion session

const _timeout = Duration(seconds: 10);
final _file = Uint8List.fromList(List.generate(200000, (i) => i % 251));

void main() {
  group('guide', skip: skipUnlessBuilt, () {
    late HttpServer server;
    late LiveClient live;
    late HttpClient http;
    late String base;
    late Completer<String> notes;
    late Completer<void> paused;

    Future<void> answer(io.HttpRequest req) async {
      final res = req.response;
      switch (req.uri.path) {
        case '/profile':
          res.write(req.headers.value('accept'));
        case '/log':
          res.add(_file);
        case '/notes':
          notes.complete(await utf8.decoder.bind(req).join());
        case '/map':
          res.headers.set('ETag', '"1"');
          final range = req.headers.value('range');
          if (range == null) {
            res.contentLength = _file.length;
            res.add(Uint8List.sublistView(_file, 0, _file.length ~/ 2));
            await res.flush();
            return paused.future;
          }
          final start = int.parse(range.substring(6, range.length - 1));
          res
            ..statusCode = HttpStatus.partialContent
            ..contentLength = _file.length - start
            ..headers.set('Content-Range', 'bytes $start-${_file.length - 1}/${_file.length}')
            ..add(Uint8List.sublistView(_file, start));
        case '/login':
          res.headers.add('Set-Cookie', 'sid=1; Path=/');
        default:
          res.write('${req.headers.value('cookie')} ${req.headers.value('accept-language')}');
      }
      await res.close();
    }

    setUp(() async {
      notes = Completer();
      paused = Completer();
      server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
      base = 'http://127.0.0.1:${server.port}';
      server.listen((req) => answer(req).ignore());
      live = LiveClient.open();
      http = live.client;
    });

    tearDown(() async {
      if (!paused.isCompleted) paused.complete();
      live.close();
      await server.close(force: true);
    });

    test('requests and streams', () async {
      expect(await loadProfile(http, '$base/profile'), 'application/json');
      final log = BytesBuilder();
      await readLog(http, '$base/log', log.add).timeout(_timeout);
      expect(log.takeBytes(), _file);
      await expectLater(
        readLog(http, 'http://127.0.0.1:1/', log.add).timeout(_timeout),
        throwsA(isA<DirectException>()),
      );
      await sendNotes(http, '$base/notes', ['one ', 'two ', 'three']);
      expect(await notes.future.timeout(_timeout), 'one two three');
    });

    test('a download pauses and resumes', () async {
      final dir = await Directory.systemTemp.createTemp('nv_http_guide');
      final file = File('${dir.path}/map.bin');
      final download = MapDownload(http);
      final id = download.start('$base/map', file.path);
      await download.progress(id).firstWhere((p) => p.bytesTransferred > 0).timeout(_timeout);
      final token = await download.pause(id);
      expect(file.existsSync(), isFalse);
      final done = http.transferState
          .firstWhere((e) => e.event.transferId == id && e.event.state == HttpTransferState.completed);
      expect(download.resume(id, token!), id);
      await done.timeout(_timeout);
      expect(file.readAsBytesSync(), _file);
      await dir.delete(recursive: true);
    });

    test('a session keeps its cookies until sign-out', () async {
      final wire = HttpSessionConfig(
        engine: accountSession.engine,
        ssrfPolicy: HttpSsrfPolicy.allowLoopback,
        schemePolicy: HttpSchemePolicy.httpAndHttps,
        tls: accountSession.tls,
        proxy: accountSession.proxy,
        cache: accountSession.cache,
        cookies: accountSession.cookies,
        constraints: accountSession.constraints,
        redirectPolicy: accountSession.redirectPolicy,
        defaultHeaders: accountSession.defaultHeaders,
        tracePropagation: accountSession.tracePropagation,
      );
      final strict = http.createSession(accountSession);
      await expectLater(http.sendWithSession(strict, get('$base/me')), throwsA(isA<DirectException>()));
      final session = http.createSession(wire);
      await http.sendWithSession(session, get('$base/login'));
      expect(utf8.decode((await http.sendWithSession(session, get('$base/me'))).body), 'sid=1 en');
      signOut(http, session);
      await expectLater(http.sendWithSession(session, get('$base/me')), throwsA(isA<DirectException>()));
    });
  });
}
