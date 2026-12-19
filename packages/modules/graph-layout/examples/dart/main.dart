import 'dart:typed_data';

import 'package:nativeview_graph_layout_dart/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';

/// Minimal wire [NvServiceTransport] for standalone execution.
/// In a NativeView app, load `GraphLayoutModule` and pass `NvRuntimeRouterTransport`.
final class _LocalGraphLayoutTransport implements NvServiceTransport {
  int _nextId = 1;
  final Map<int, GraphInput> _graphs = <int, GraphInput>{};

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    final w = WireWriter();
    switch (methodId) {
      case GraphLayoutDirectConstants.methodCreateGraph:
        final r = WireReader(request);
        final input = GraphInput.decodeWire(r);
        r.requireEnd();
        final id = _nextId++;
        _graphs[id] = input;
        w.putU64(id);
        return w.toBytes();
      case GraphLayoutDirectConstants.methodDestroyGraph:
        final r = WireReader(request);
        final id = r.readU64();
        r.requireEnd();
        if (_graphs.remove(id) == null) {
          throw DirectException(ModStatus.nullHandle.code, 'closed handle');
        }
        return Uint8List(0);
      case GraphLayoutDirectConstants.methodDefaultOverviewParams:
        const OverviewParams(
          leafRadius: 1.0,
          leafGap: 0.8,
          clusterPad: 1.5,
          force: ForceParams(
            iterations: 300,
            theta: 0.9,
            charge: 0.3,
            linkGap: 5.0,
            gravity: 0.1,
            velocityDecay: 0.4,
            padding: 1.0,
            seed: 1,
          ),
        ).encodeWire(w);
        return w.toBytes();
      case GraphLayoutDirectConstants.methodComputeOverview:
        final r = WireReader(request);
        final id = r.readU64();
        OverviewParams.decodeWire(r);
        r.requireEnd();
        final g = _graphs[id];
        if (g == null) {
          throw DirectException(ModStatus.nullHandle.code, 'closed handle');
        }
        final pos = List<Pt>.generate(g.parents.length, (i) => Pt(x: i * 2.0, y: 0.0));
        final rad = g.parents.map((p) => p == 0xFFFFFFFF ? 4.0 : 1.0).toList();
        OverviewLayout(pos: pos, radius: rad).encodeWire(w);
        return w.toBytes();
      case GraphLayoutDirectConstants.methodShortestPath:
        final r = WireReader(request);
        final id = r.readU64();
        final from = r.readU32();
        final to = r.readU32();
        r.readBool();
        final n = r.readU32();
        for (var i = 0; i < n; i++) {
          r.readU32();
        }
        r.requireEnd();
        if (!_graphs.containsKey(id)) {
          throw DirectException(ModStatus.nullHandle.code, 'closed handle');
        }
        w.putBool(true);
        w.putU32(2);
        PathStep(node: from, edge: null).encodeWire(w);
        PathStep(node: to, edge: 2).encodeWire(w);
        return w.toBytes();
      default:
        throw DirectException(ModStatus.unsupported.code, 'unknown method');
    }
  }

  @override
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    NvCancelToken? cancelToken,
  }) async =>
      invokeSync(serviceId, methodId, request);

  @override
  Stream<NvRawHostEvent> events(int serviceId) => const Stream<NvRawHostEvent>.empty();
}

void main() {
  NvServiceRegistry.setDefaultTransport(_LocalGraphLayoutTransport());
  // #region quickstart
  final layouts = GraphLayoutClient();
  const noParent = 0xFFFFFFFF;

  final graph = layouts.createGraph(
    const GraphInput(
      parents: <int>[noParent, noParent, 0, 0, 1],
      orders: <int>[0, 1, 10, 20, 0],
      edgeFrom: <int>[2, 3, 2],
      edgeTo: <int>[3, 4, 4],
      edgeKind: <int>[1, 2, 1],
    ),
  );
  try {
    final params = layouts.defaultOverviewParams();
    final overview = layouts.computeOverview(graph, params);
    assert(overview.pos.length == 5);

    final path = layouts.shortestPath(graph, 2, 4, true, const <int>[]);
    assert(path != null && path.length == 2);
    // #endregion quickstart
    print('Dart GraphLayoutClient example passed: ${overview.pos.length} nodes');
  } finally {
    graph.close();
  }
}
