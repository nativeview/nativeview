/// Builds an in-memory [NvSceneTree] carrying `nv.shader` ([ShaderTable]) and renders it
/// through [NvScenePainter] + [NvShaderTablePainter] inside a Flutter [LeafRenderObjectWidget].
library;

import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/foundation.dart' show listEquals;
import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_shader_flutter/nativeview_shader_flutter.dart';

import 'state.dart';

/// Resource ID used for the showcase's `nv.res.shader_uniforms` payload.
const int showcaseUniformsResourceId = 1;

/// In-memory [NvSceneResources] container serving flat `nv.res.shader_uniforms` bytes.
final class InMemoryShaderResources implements NvSceneResources {
  InMemoryShaderResources([Map<int, (Key64, Uint8List)>? initial])
      : _entries = <int, (Key64, Uint8List)>{...?initial};

  final Map<int, (Key64, Uint8List)> _entries;

  @override
  final ResourceVersions versions = ResourceVersions();

  void setResource(int id, Key64 kind, Uint8List bytes) {
    _entries[id] = (kind, bytes);
  }

  @override
  Uint8List? payload(int resourceId, {required Key64 expectedKind}) {
    final entry = _entries[resourceId];
    if (entry == null || entry.$1 != expectedKind) {
      return null;
    }
    return entry.$2;
  }
}

final class _TableSpec {
  const _TableSpec(this.key, this.words, this.sparse, this.defaults);

  final Key64 key;
  final int words;
  final bool sparse;
  final List<int> defaults;
}

final _visualSpec = _TableSpec(
  VisualTable.key,
  VisualTable.words,
  !VisualTable.dense,
  VisualTable.defaults,
);
final _shaderSpec = _TableSpec(
  ShaderTable.key,
  ShaderTable.words,
  !ShaderTable.dense,
  ShaderTable.defaults,
);

final class _TableBuffer {
  _TableBuffer(this.spec, this.slot);

  final _TableSpec spec;
  final int slot;
  final Map<int, Uint32List> rows = <int, Uint32List>{};
}

final class _MiniSceneBuilder {
  static const Key64 _schema = Key64(0x1234, 0x5678);

  final List<Rect> _rects = <Rect>[Rect.zero];
  final List<int> _parents = <int>[0];
  final List<List<int>> _children = <List<int>>[<int>[]];
  final Map<Key64, _TableBuffer> _tables = <Key64, _TableBuffer>{};
  final Map<int, int> _primarySlots = <int, int>{};

  int addNode(Rect rect, {int parent = 0}) {
    final index = _rects.length;
    _rects.add(rect);
    _parents.add(parent);
    _children.add(<int>[]);
    if (parent != 0) {
      _children[parent].add(index);
    }
    return index;
  }

  Uint32List _row(_TableSpec spec, int index, {bool primary = false}) {
    final table = _tables.putIfAbsent(
      spec.key,
      () => _TableBuffer(spec, _tables.length),
    );
    if (primary) {
      _primarySlots[index] = table.slot;
    }
    return table.rows.putIfAbsent(index, () => Uint32List.fromList(spec.defaults));
  }

  void bits(_TableSpec spec, int index, FieldSpec f, int value, {bool primary = false}) {
    final row = _row(spec, index, primary: primary);
    final mask = f.bits >= 32 ? 0xFFFFFFFF : ((1 << f.bits) - 1) << f.shift;
    row[f.word] = (row[f.word] & ~mask & 0xFFFFFFFF) | ((value << f.shift) & mask);
  }

  void f32(_TableSpec spec, int index, FieldSpec f, double value, {bool primary = false}) {
    final bd = ByteData(4)..setFloat32(0, value, Endian.little);
    bits(spec, index, f, bd.getUint32(0, Endian.little), primary: primary);
  }

  NvSceneTree build({
    int frameId = 1,
    List<int> dirtyResources = const <int>[],
  }) {
    final cap = _rects.length;
    final rows = Uint32List(cap * nodeRowWords);
    final rects = Float32List(cap * layoutRectFloats);
    final kids = <int>[];
    for (var i = 1; i < cap; i++) {
      final b = i * nodeRowWords;
      rows[b + 4] = _parents[i];
      rows[b + 5] = kids.length;
      rows[b + 6] = _children[i].length;
      final primary = _primarySlots[i] ?? primarySlotNone;
      rows[b + 7] = ((primary & 0xFF) << 8) | (1 << 24);
      kids.addAll(_children[i]);
      final r = _rects[i];
      rects.setAll(i * layoutRectFloats, <double>[r.left, r.top, r.width, r.height]);
    }
    final tables = <TableReader>[];
    for (final t in _tables.values) {
      final spec = t.spec;
      for (final i in t.rows.keys) {
        rows[i * nodeRowWords + (t.slot >>> 5)] |= 1 << (t.slot & 31);
      }
      final owners = spec.sparse ? (t.rows.keys.toList()..sort()) : null;
      final count = owners?.length ?? cap;
      final words = Uint32List(count * spec.words);
      for (var r = 0; r < count; r++) {
        final idx = owners?[r] ?? r;
        words.setAll(r * spec.words, t.rows[idx] ?? spec.defaults);
      }
      tables.add(
        owners == null
            ? TableReader(
                key: spec.key,
                slot: t.slot,
                words: spec.words,
                rowCount: count,
                rows: ByteData.sublistView(words),
              )
            : TableReader.sparse(
                key: spec.key,
                slot: t.slot,
                words: spec.words,
                rows: ByteData.sublistView(words),
                owners: owners,
              ),
      );
    }
    return NvSceneTree(
      SceneReader(
        expectedSchema: _schema,
        schemaHash: _schema,
        frameId: Key64(frameId, 0),
        sceneEpoch: 1,
        dirtyResources: Uint32List.fromList(dirtyResources),
        nodeCapacity: cap,
        rows: rows,
        rects: rects,
        textSlab: Uint8List(0),
        childrenSlab: Uint32List.fromList(kids),
        dirtyIndices: Uint32List(0),
        removedIds: Uint32List(0),
        tables: tables,
        scrollOffsets: Uint32List(0),
        facts: sceneFactEntries(
          topLayerStates: Uint8List(cap),
          boxKinds: Uint8List(cap),
          layoutDirection: Uint8List(cap),
          closeTarget: 0,
          topmostModal: 0,
        ),
      ),
    );
  }
}

/// Builds a live [NvSceneTree] containing a dark slate root and a `nv.shader` node driven by [config].
NvSceneTree buildShowcaseSceneTree(
  ShaderShowcaseConfig config,
  Size stageSize, {
  int frameId = 1,
  List<int> dirtyResources = const <int>[],
}) {
  final width = math.max(
    1.0,
    stageSize.width.isFinite ? stageSize.width : ShaderShowcaseConfig.referenceWidth,
  );
  final height = math.max(
    1.0,
    stageSize.height.isFinite ? stageSize.height : ShaderShowcaseConfig.referenceHeight,
  );

  final b = _MiniSceneBuilder();
  final root = b.addNode(Rect.fromLTWH(0, 0, width, height));
  b.bits(_visualSpec, root, VisualTable.background, packShaderRgba(15, 23, 42));

  final radius = config.clipToBounds
      ? config.cornerRadius.clamp(0.0, math.min(width, height) * 0.5).toDouble()
      : 0.0;
  final shaderNode = b.addNode(Rect.fromLTWH(0, 0, width, height), parent: root);
  b
    ..f32(_visualSpec, shaderNode, VisualTable.borderRadius, radius)
    ..bits(_visualSpec, shaderNode, VisualTable.cornerCurve, config.cornerCurve.wireValue)
    ..f32(_visualSpec, shaderNode, VisualTable.borderWidth, 1.5)
    ..bits(_visualSpec, shaderNode, VisualTable.borderColor, packShaderRgba(148, 163, 184, 96))
    ..bits(_shaderSpec, shaderNode, ShaderTable.preset, config.preset.wireValue, primary: true)
    ..bits(_shaderSpec, shaderNode, ShaderTable.source, 0, primary: true)
    ..bits(_shaderSpec, shaderNode, ShaderTable.uniforms, showcaseUniformsResourceId, primary: true)
    ..f32(_shaderSpec, shaderNode, ShaderTable.timeS, config.sanitizedTimeS, primary: true)
    ..bits(_shaderSpec, shaderNode, ShaderTable.shaderFlags, config.shaderFlags, primary: true);

  return b.build(frameId: frameId, dirtyResources: dirtyResources);
}

/// Live stage widget painting [NvShaderTablePainter] via [NvScenePainter].
final class NvShaderSceneStage extends LeafRenderObjectWidget {
  const NvShaderSceneStage({
    super.key,
    required this.config,
  });

  final ShaderShowcaseConfig config;

  @override
  RenderObject createRenderObject(BuildContext context) {
    final dpr = MediaQuery.maybeDevicePixelRatioOf(context) ?? 1.0;
    return _RenderShaderSceneStage(config, dpr);
  }

  @override
  void updateRenderObject(
    BuildContext context,
    covariant _RenderShaderSceneStage renderObject,
  ) {
    renderObject
      ..config = config
      ..devicePixelRatio = MediaQuery.maybeDevicePixelRatioOf(context) ?? 1.0;
  }
}

final class _RenderShaderSceneStage extends RenderBox {
  _RenderShaderSceneStage(this._config, this._devicePixelRatio) {
    _shaderPainter = NvShaderTablePainter();
    _painter = NvScenePainter(tablePainters: <NvTablePainter>[_shaderPainter]);
    _syncUniformResource();
  }

  ShaderShowcaseConfig _config;
  double _devicePixelRatio;
  int _frameId = 1;
  Uint8List? _lastUniformBytes;
  List<int> _pendingDirtyResources = const <int>[];
  NvSceneTree? _cachedTree;
  Size? _cachedTreeSize;
  final InMemoryShaderResources _resources = InMemoryShaderResources();
  late final NvShaderTablePainter _shaderPainter;
  late final NvScenePainter _painter;

  ShaderShowcaseConfig get config => _config;
  set config(ShaderShowcaseConfig value) {
    if (_config == value) {
      return;
    }
    _config = value;
    _frameId++;
    _cachedTree = null;
    _syncUniformResource();
    markNeedsPaint();
  }

  double get devicePixelRatio => _devicePixelRatio;
  set devicePixelRatio(double value) {
    if (_devicePixelRatio == value) {
      return;
    }
    _devicePixelRatio = value;
    markNeedsPaint();
  }

  void _syncUniformResource() {
    final bytes = _config.encodeUniformBytes();
    final changed = _lastUniformBytes != null && !listEquals(_lastUniformBytes, bytes);
    _lastUniformBytes = bytes;
    _resources.setResource(
      showcaseUniformsResourceId,
      ShaderTable.uniformsResourceKind,
      bytes,
    );
    if (changed) {
      _pendingDirtyResources = const <int>[showcaseUniformsResourceId];
    }
  }

  void _onPainterRepaint() {
    markNeedsPaint();
  }

  @override
  void attach(PipelineOwner owner) {
    super.attach(owner);
    _shaderPainter.repaint.addListener(_onPainterRepaint);
  }

  @override
  void detach() {
    _shaderPainter.repaint.removeListener(_onPainterRepaint);
    super.detach();
  }

  @override
  void performLayout() {
    size = constraints.constrain(
      const Size(
        ShaderShowcaseConfig.referenceWidth,
        ShaderShowcaseConfig.referenceHeight,
      ),
    );
  }

  @override
  void paint(PaintingContext context, Offset offset) {
    if (size.isEmpty) {
      return;
    }
    final dirty = _pendingDirtyResources;
    if (_cachedTree == null || _cachedTreeSize != size || dirty.isNotEmpty) {
      _cachedTree = buildShowcaseSceneTree(
        _config,
        size,
        frameId: _frameId,
        dirtyResources: dirty,
      );
      _cachedTreeSize = size;
      _pendingDirtyResources = const <int>[];
    }
    _painter.paint(
      context.canvas,
      _cachedTree!,
      offset,
      resources: _resources,
      devicePixelRatio: _devicePixelRatio,
    );
  }

  @override
  void dispose() {
    _shaderPainter.repaint.removeListener(_onPainterRepaint);
    _painter.dispose();
    super.dispose();
  }
}
