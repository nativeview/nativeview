import 'dart:convert';
import 'dart:io' hide HttpClient, HttpRequest, HttpResponse;
import 'dart:io' as io;
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_http_dart/nativeview_http_dart.dart';

/// Wire [NvServiceTransport] backed by `dart:io` [io.HttpClient] for standalone execution.
/// In a NativeView host surface, pass `NvRuntimeRouterTransport(api, session.rawHandle)`.
final class _DartIoHttpTransport implements NvServiceTransport {
  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) =>
      throw DirectException(ModStatus.unsupported.code, 'async only');

  @override
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    NvCancelToken? cancelToken,
  }) async {
    final r = WireReader(request);
    final req = HttpRequest.decodeWire(r);
    r.requireEnd();
    final ioClient = io.HttpClient();
    try {
      final ioReq = await ioClient.getUrl(Uri.parse(req.url));
      for (final h in req.headers) {
        ioReq.headers.add(h.name, h.value);
      }
      final ioResp = await ioReq.close();
      final chunks = await ioResp.fold<List<int>>(<int>[], (acc, b) => acc..addAll(b));
      final headers = <HttpHeader>[];
      ioResp.headers.forEach((name, values) {
        for (final v in values) {
          headers.add(HttpHeader(name: name, value: v));
        }
      });
      final out = HttpResponse(
        status: ioResp.statusCode,
        headers: headers,
        body: Uint8List.fromList(chunks),
        finalUrl: req.url,
        protocol: HttpProtocol.http11,
      );
      final w = WireWriter();
      out.encodeWire(w);
      return w.toBytes();
    } finally {
      ioClient.close();
    }
  }

  @override
  Stream<NvRawHostEvent> events(int serviceId) => const Stream<NvRawHostEvent>.empty();
}

Future<void> main() async {
  final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
  server.listen((io.HttpRequest req) async {
    req.response
      ..statusCode = HttpStatus.ok
      ..write('hello-from-dart-example-server');
    await req.response.close();
  });

  try {
    NvServiceRegistry.setDefaultTransport(_DartIoHttpTransport());
    // #region quickstart
    final http = HttpClient();
    final response = await http.send(HttpRequest(
      method: HttpMethod.getValue,
      url: 'http://127.0.0.1:${server.port}/hello',
      headers: const <HttpHeader>[HttpHeader(name: 'X-Client', value: 'nativeview-dart')],
      body: Uint8List(0),
      timeoutMs: 0,
      maxResponseBytes: 0,
      followRedirects: true,
      sessionId: 0,
      connectTimeoutMs: 0,
      readTimeoutMs: 0,
    ));
    final body = utf8.decode(response.body);
    // #endregion quickstart

    assert(response.status == 200 && body == 'hello-from-dart-example-server');
    print('Dart HttpClient example passed (${response.status}): $body');
  } finally {
    await server.close(force: true);
  }
}
