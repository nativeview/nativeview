import 'dart:convert';
import 'dart:io' hide HttpRequest;

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_http_dart/nativeview_http_dart.dart';
import 'package:test/test.dart';

import 'support/live.dart';

void main() {
  test('send reaches a live server and reports status, headers, body, and errors', () async {
    final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
    server.listen((req) async {
      final res = req.response;
      if (req.uri.path == '/hello') {
        res
          ..headers.set('X-Test-Server', 'dart-loopback')
          ..write('hello');
      } else if (req.uri.path == '/echo' && req.method == 'POST') {
        res.write('echo:${await utf8.decoder.bind(req).join()}');
      } else {
        res.statusCode = HttpStatus.notFound;
      }
      await res.close();
    });
    final live = LiveClient.open();
    final base = 'http://127.0.0.1:${server.port}';
    try {
      final hello = await live.client.send(request('$base/hello'));
      expect(hello.status, 200);
      expect(utf8.decode(hello.body), 'hello');
      expect(
        hello.headers.where((h) => h.name.toLowerCase() == 'x-test-server').single.value,
        'dart-loopback',
      );

      final echo = await live.client.send(
        request('$base/echo', method: HttpMethod.post, body: utf8.encode('payload')),
      );
      expect(utf8.decode(echo.body), 'echo:payload');

      expect((await live.client.send(request('$base/nope'))).status, 404);
      await expectLater(
        live.client.send(request('file:///etc/passwd')),
        throwsA(isA<DirectException>()),
      );
    } finally {
      live.close();
      await server.close(force: true);
    }
  }, skip: skipUnlessBuilt);
}
