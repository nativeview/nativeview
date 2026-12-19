import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_query_dart/ffi.dart';

String _findRepoRoot() {
  for (var dir = Directory.current.absolute; dir.parent.path != dir.path; dir = dir.parent) {
    if (File('${dir.path}/Cargo.lock').existsSync()) return dir.path;
  }
  throw StateError('Could not locate repo root');
}

String _dylibName(String stem) =>
    Platform.isWindows ? '$stem.dll' : Platform.isMacOS ? 'lib$stem.dylib' : 'lib$stem.so';

void main() {
  final root = _findRepoRoot();
  final rtPath = Platform.environment['NV_RUNTIME_LIB'] ?? '$root/target/debug/${_dylibName('nv_runtime')}';
  final modPath = Platform.environment['NV_QUERY_DYLIB'] ?? '$root/target/debug/${_dylibName('nativeview_query')}';

  final api = RuntimeApi.open(rtPath);
  final queryMod = QueryModule.load(modPath);
  final session = RuntimeSession(api, width: 390, height: 844, scaleFactor: 2);
  final router = NvRuntimeRouterTransport(api, session.rawHandle);

  try {
    // #region quickstart
    final query = QueryClient.transport(router);
    final client = query.createClient(const QueryClientConfig(
      baseUrl: 'https://api.example.com',
      rpcPrefix: '/rpc',
      defaultStaleTimeMs: 60000,
      defaultGcTimeMs: 300000,
      bearerToken: null,
      allowLoopback: false,
      timeoutMs: 10000,
    ));

    const opts = QueryOptions(
      staleTimeMs: 60000,
      gcTimeMs: 300000,
      retryCount: 0,
      refetchOnFocus: true,
      refetchOnReconnect: true,
    );
    final slot = query.subscribe(
      client,
      'app.v1.Users/Get',
      Uint8List.fromList(utf8.encode('id=42')),
      const <String>['users'],
      opts,
    );
    query.setQueryData(
      client,
      'app.v1.Users/Get',
      Uint8List.fromList(utf8.encode('id=42')),
      Uint8List.fromList(utf8.encode('alice')),
    );

    final snap = query.read(client, slot);
    final invalidated = query.invalidateTag(client, 'users');
    final snapshotBytes = query.dehydrate(client);
    query.destroyClient(client);
    // #endregion quickstart

    if (snap.state != QueryEntryState.fresh ||
        invalidated != 1 ||
        utf8.decode(snapshotBytes.sublist(0, 4)) != 'NV0Q') {
      throw StateError('Unexpected query example state');
    }
    print('Dart QueryClient example passed');
  } finally {
    router.dispose();
    queryMod.unregister();
    session.dispose();
  }
}
