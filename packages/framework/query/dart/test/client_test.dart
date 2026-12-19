import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_query_dart/ffi.dart';
import 'package:test/test.dart';

String? _findRepoRoot() {
  final envRoot = Platform.environment['NV_REPO_ROOT'];
  if (envRoot != null && envRoot.isNotEmpty && File('$envRoot/Cargo.lock').existsSync()) {
    return envRoot;
  }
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
  final modPath = Platform.environment['NV_QUERY_LIB'] ??
      Platform.environment['NV_QUERY_DYLIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nativeview_query')}' : null);
  final liveReady = rtPath != null &&
      File(rtPath).existsSync() &&
      modPath != null &&
      File(modPath).existsSync();

  test(
    'QueryClient live runtime exercises async fetch, runAction invalidation, NV0Q hydration, and slotsChanged fan-out/stress',
    () async {
      final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
      server.listen((HttpRequest req) async {
        await req.drain<void>();
        if (req.uri.path.contains('UpdateUser')) {
          req.response
            ..statusCode = HttpStatus.ok
            ..headers.set('Content-Type', 'application/cbor')
            ..headers.set('Nv-Invalidate', 'users')
            ..write('updated-dart');
        } else {
          req.response
            ..statusCode = HttpStatus.ok
            ..headers.set('Content-Type', 'application/cbor')
            ..write('user:alice-dart');
        }
        await req.response.close();
      });

      final api = RuntimeApi.open(rtPath!);
      final queryMod = QueryModule.load(modPath!);
      final session = RuntimeSession(api, width: 390, height: 844, scaleFactor: 2);
      final router = NvRuntimeRouterTransport(api, session.rawHandle);
      final query = QueryClient.transport(router);

      final ev1 = <QuerySlotsChangedEvent>[];
      final ev2 = <QuerySlotsChangedEvent>[];
      final sub1 = query.slotsChanged.listen(ev1.add);
      final sub2 = query.slotsChanged.listen(ev2.add);

      try {
        final cfg = QueryClientConfig(
          baseUrl: 'http://127.0.0.1:${server.port}',
          rpcPrefix: '/rpc',
          defaultStaleTimeMs: 60000,
          defaultGcTimeMs: 300000,
          bearerToken: 'dart-tok',
          allowLoopback: true,
          timeoutMs: 5000,
        );
        final h = query.createClient(cfg);
        expect(query.liveClientCount(), 1);

        const opts = QueryOptions(
          staleTimeMs: 60000,
          gcTimeMs: 300000,
          retryCount: 0,
          refetchOnFocus: true,
          refetchOnReconnect: true,
        );
        final slot = query.subscribe(
          h,
          'app.v1.Users/Get',
          Uint8List.fromList(utf8.encode('id=1')),
          const <String>['users'],
          opts,
        );
        expect(query.read(h, slot).state, QueryEntryState.pending);

        // 1. Live async fetch
        final fetched = await query.fetch(h, slot);
        expect(fetched.state, QueryEntryState.fresh);
        expect(utf8.decode(fetched.dataBytes!), 'user:alice-dart');
        expect(query.isStale(h, slot), isFalse);

        // 2. Live async runAction with X-NV-Invalidate-Tags: users
        final act = await query.runAction(
          h,
          'app.v1.Users/UpdateUser',
          Uint8List.fromList(utf8.encode('patch')),
        );
        expect(utf8.decode(act), 'updated-dart');
        expect(query.isStale(h, slot), isTrue);
        expect(query.onFocus(h), contains(slot));
        expect(query.onReconnect(h), contains(slot));

        // 3. NV0Q v2 dehydrate/hydrate
        final nv0q = query.dehydrate(h);
        expect(utf8.decode(nv0q.sublist(0, 4)), 'NV0Q');
        final h2 = query.createClient(cfg);
        expect(query.hydrate(h2, nv0q), 1);
        final slot2 = query.subscribe(
          h2,
          'app.v1.Users/Get',
          Uint8List.fromList(utf8.encode('id=1')),
          const <String>[],
          opts,
        );
        expect(utf8.decode(query.read(h2, slot2).dataBytes!), 'user:alice-dart');

        // 4. Fan-out, unsubscribe, and 100-update stress burst
        await Future<void>.delayed(const Duration(milliseconds: 20));
        expect(ev1.length, greaterThan(0));
        expect(ev2.length, greaterThan(0));
        final c1Before = ev1.length;
        await sub2.cancel();
        final c2Frozen = ev2.length;

        for (var i = 0; i < 100; i++) {
          query.setQueryData(
            h,
            'app.v1.Users/Get',
            Uint8List.fromList(utf8.encode('id=1')),
            Uint8List.fromList(utf8.encode('v-$i')),
          );
        }
        await Future<void>.delayed(const Duration(milliseconds: 30));
        expect(ev1.length, greaterThanOrEqualTo(c1Before + 100));
        expect(ev2.length, c2Frozen);

        query.destroyClient(h2);
        query.destroyClient(h);
        expect(query.liveClientCount(), 0);
      } finally {
        await sub1.cancel();
        await sub2.cancel();
        router.dispose();
        queryMod.unregister();
        session.dispose();
        await server.close(force: true);
      }
    },
    skip: liveReady ? false : 'Build libnv_runtime and libnativeview_query first',
  );
}
