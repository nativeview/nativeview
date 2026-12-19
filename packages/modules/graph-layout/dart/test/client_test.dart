import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_graph_layout_dart/ffi.dart';
import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:test/test.dart';

const int _noParent = 0xFFFFFFFF;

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

GraphInput _sampleGraph() => const GraphInput(
      parents: <int>[_noParent, _noParent, 0, 0, 1],
      orders: <int>[0, 1, 10, 20, 0],
      edgeFrom: <int>[2, 3, 2],
      edgeTo: <int>[3, 4, 4],
      edgeKind: <int>[1, 2, 1],
    );

void _verifyClient(GraphLayoutClient client) {
  final graph = client.createGraph(_sampleGraph());
  try {
    expect(client.liveGraphCount(), 1);
    final stats = client.graphStats(graph);
    expect(stats.nodeCount, 5);
    expect(stats.edgeCount, 3);
    expect(stats.rootCount, 2);

    final ovParams = client.defaultOverviewParams();
    final layout = client.computeOverview(graph, ovParams);
    expect(layout.pos.length, 5);
    expect(layout.radius[0], greaterThan(layout.radius[2]));

    final digest = client.layoutDigest(layout);
    expect(digest, isNot(0));

    final encoded = client.encodeLayout('dart-demo', layout);
    final decoded = client.decodeLayout(encoded);
    expect(decoded.key, 'dart-demo');
    expect(client.layoutDigest(decoded.layout), digest);

    final corrupt = Uint8List.fromList(encoded);
    corrupt[0] ^= 0xFF;
    expect(() => client.decodeLayout(corrupt), throwsA(isA<DirectException>()));

    final focParams = client.defaultFocusParams();
    final focus = client.computeFocus(graph, 2, focParams, const <int>[1]);
    expect(focus.focus, 2);
    expect(focus.edges.length, 2);
    expect(focus.edges.every((e) => e.kind == 1), isTrue);

    final nb = client.neighbourhood(graph, 2, 1, 10, const <int>[2]);
    expect(nb.nodes, <int>[2]);

    final path = client.shortestPath(graph, 2, 4, true, const <int>[]);
    expect(path, isNotNull);
    expect(path!.length, 2);
    expect(path[0].node, 2);
    expect(path[0].edge, isNull);
    expect(path[1].node, 4);
    expect(path[1].edge, 2);

    final bundles = client.computeBundles(graph);
    expect(bundles.length, 2);
    expect(bundles[0].fromCluster, 0);
    expect(bundles[0].toCluster, 1);
  } finally {
    graph.close();
  }
  expect(client.liveGraphCount(), 0);
  expect(() => client.graphStats(graph), throwsA(isA<DirectException>()));
}

void main() {
  final repoRoot = _findRepoRoot();
  final rtPath = Platform.environment['NV_RUNTIME_LIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nv_runtime')}' : null);
  final modPath = Platform.environment['NV_GRAPH_LAYOUT_DYLIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nativeview_graph_layout')}' : null);
  final liveReady =
      rtPath != null && File(rtPath).existsSync() && modPath != null && File(modPath).existsSync();

  test(
    'GraphLayoutClient executes live Rust DirectGraphLayoutEngine via NvRuntimeRouterTransport and direct FFI',
    () {
      final api = RuntimeApi.open(rtPath!);
      final mod = GraphLayoutModule.load(modPath!);
      final session = RuntimeSession(api, width: 390, height: 844, scaleFactor: 2);
      final router = NvRuntimeRouterTransport(api, session.rawHandle);
      final routedClient = GraphLayoutClient.transport(router);
      final directClient = GraphLayoutClient.resolve(mod.library);

      try {
        _verifyClient(routedClient);
        _verifyClient(directClient);

        expect(
          () => router.invokeSync(
            GraphLayoutDirectConstants.serviceId,
            GraphLayoutDirectConstants.methodCreateGraph,
            Uint8List.fromList(const <int>[1, 2, 3]),
          ),
          throwsA(isA<DirectException>()),
        );
      } finally {
        directClient.dispose();
        router.dispose();
        mod.unregister();
        session.dispose();
      }
    },
    skip: liveReady
        ? false
        : 'run `cargo xtask module build graph-layout` to run live libnv_runtime GraphLayoutClient test',
  );
}
