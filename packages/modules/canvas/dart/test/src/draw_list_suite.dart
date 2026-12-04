import 'dart:typed_data';

import 'package:nativeview_canvas_dart/nativeview_canvas_dart.dart';
import 'package:nativeview_host/nativeview_host.dart';

/// Minimal zero-dependency assertion recorder (runs on both Dart VM and `dart2js`).
final class CanvasCheck {
  int passed = 0;
  int failed = 0;
  final List<String> failures = <String>[];

  void that(bool cond, String what) {
    if (cond) {
      passed++;
    } else {
      failed++;
      failures.add(what);
    }
  }

  void eq(Object? actual, Object? expected, String what) =>
      that(actual == expected, '$what: expected $expected, got $actual');
}

Uint8List _words(List<int> words) {
  final Uint8List out = Uint8List(words.length * 4);
  final ByteData view = ByteData.sublistView(out);
  for (int i = 0; i < words.length; i++) {
    view.setUint32(i * 4, words[i], Endian.little);
  }
  return out;
}

int _f32(double v) => (ByteData(4)..setFloat32(0, v, Endian.little)).getUint32(0, Endian.little);

int _rgba(int r, int g, int b, [int a = 255]) =>
    (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);

class _LogSink implements NvDrawListSink {
  final List<String> ops = <String>[];

  @override
  void onClear(int color) => ops.add('clear:$color');

  @override
  void onFillRect(double x, double y, double w, double h, int color) => ops.add('rect:$x,$y,$w,$h,$color');

  @override
  void onFillRoundedRect(double x, double y, double w, double h, double radius, int color) =>
      ops.add('rrect:$x,$y,$w,$h,$radius,$color');

  @override
  void onFillCircle(double cx, double cy, double radius, int color) => ops.add('circle:$cx,$cy,$radius,$color');

  @override
  void onStrokeLine(double x0, double y0, double x1, double y1, double width, int color) =>
      ops.add('line:$x0,$y0,$x1,$y1,$width,$color');

  @override
  void onStrokePolylineStart(int count, double width, int color) => ops.add('poly:$count,$width,$color');

  @override
  void onStrokePolylinePoint(int index, double x, double y) => ops.add('pt$index:$x,$y');

  @override
  void onStrokePolylineEnd() => ops.add('polyEnd');

  @override
  void onClipRect(double x, double y, double w, double h) => ops.add('clip:$x,$y,$w,$h');

  @override
  void onRestoreClip() => ops.add('restore');
}

final class _ThrowingClipSink extends _LogSink {
  @override
  void onClipRect(double x, double y, double w, double h) {
    super.onClipRect(x, y, w, h);
    if (ops.length == 2) {
      throw StateError('paint boom');
    }
  }
}

final class _ThrowingClearSink extends _LogSink {
  @override
  void onClear(int color) {
    super.onClear(color);
    throw StateError('clear boom');
  }
}

Uint8List _all8Ops() {
  final int c1 = _rgba(1, 2, 3, 4);
  final int white = _rgba(255, 255, 255, 255);
  return _words(<int>[
    8,
    NvDrawList.opClear, c1,
    NvDrawList.opFillRect, _f32(1.0), _f32(2.0), _f32(3.0), _f32(4.0), white,
    NvDrawList.opFillRoundedRect, _f32(0.0), _f32(0.0), _f32(10.0), _f32(10.0), _f32(2.5), white,
    NvDrawList.opFillCircle, _f32(5.0), _f32(6.0), _f32(3.0), white,
    NvDrawList.opStrokeLine, _f32(0.0), _f32(0.0), _f32(3.0), _f32(4.0), _f32(2.0), white,
    NvDrawList.opStrokePolyline, _f32(1.5), white, 3,
    _f32(0.0), _f32(0.0), _f32(5.0), _f32(7.5), _f32(-2.0), _f32(12.0),
    NvDrawList.opClipRect, _f32(1.0), _f32(2.0), _f32(30.0), _f32(40.0),
    NvDrawList.opRestoreClip,
  ]);
}

/// Golden vector parity, `CanvasTable` metadata, and `MAX_CLIP_DEPTH = 64` balancing (VM + JS).
void runDrawListSuite(CanvasCheck c) {
  c.eq(NvCanvasTables.all.length, 1, 'NvCanvasTables.all length');
  c.eq(nvCanvasTables.single.name, 'nv.canvas', 'canvas table name');
  c.eq(CanvasTable.key, Key64.of('nv.canvas'), 'CanvasTable.key');
  c.eq(CanvasTable.drawListResourceKind, NvDrawList.kind, 'CanvasTable.drawListResourceKind');
  c.eq(drawListResourceKind, NvDrawList.kind, 'drawListResourceKind');
  for (final f in nvCanvasTables.single.fields) {
    c.that(f.fits(CanvasTable.words), 'canvas field fits');
  }

  final tableWords = ByteData(CanvasTable.words * 4);
  for (var i = 0; i < CanvasTable.words; i++) {
    tableWords.setUint32(i * 4, CanvasTable.defaults[i], Endian.little);
  }
  tableWords
    ..setUint32(CanvasTable.drawList.word * 4, 11, Endian.little)
    ..setUint32(CanvasTable.generation.word * 4, 3, Endian.little);
  final reader = TableReader(key: CanvasTable.key, slot: 0, words: CanvasTable.words, rowCount: 1, rows: tableWords);
  c.eq(reader.resource(0, CanvasTable.drawList), 11, 'CanvasTable.drawList read');
  c.eq(reader.u32(0, CanvasTable.generation), 3, 'CanvasTable.generation read');

  final emptyRes = validateNvDrawList(Uint8List(4));
  c.that(emptyRes.isOk, 'validateNvDrawList empty ok');
  c.eq(emptyRes.opCount, 0, 'validateNvDrawList empty opCount');
  c.eq(validateNvDrawList(Uint8List(2)).errorCode, NvDrawListErrorCode.truncated, 'validateNvDrawList truncated');

  c.that(NvDrawList.kind == Key64.of('nv.res.draw_list'), 'draw list kind key');
  c.eq(NvDrawList.headerSize, 4, 'header size');
  c.eq(NvDrawList.maxDrawOps, 65536, 'maxDrawOps');
  c.eq(NvDrawList.maxPolylinePoints, 16384, 'maxPolylinePoints');
  c.eq(NvDrawList.maxClipDepth, 64, 'maxClipDepth');

  final Uint8List all8 = _all8Ops();
  c.eq(all8.lengthInBytes, 44 * 4, 'exact 44-word FlatResource byte length');

  // Subview with non-zero byte offset decodes cleanly.
  final Uint8List padded = Uint8List(all8.length + 7);
  padded.setRange(3, 3 + all8.length, all8);
  final Uint8List sliced = Uint8List.sublistView(padded, 3, 3 + all8.length);
  final _LogSink log = _LogSink();
  c.that(NvDrawList.decode(sliced, log) == null, 'all 8 ops decode from offset subview');
  c.eq(NvDrawList.opCount(sliced), 8, 'opCount');
  c.eq(log.ops.length, 12, '8 ops + 3 polyline points + polyEnd');
  c.that(log.ops[5] == 'poly:3,1.5,${_rgba(255, 255, 255, 255)}', 'polyline header');
  c.that(log.ops[7] == 'pt1:5.0,7.5' || log.ops[7] == 'pt1:5,7.5', 'polyline vertex 1');
  c.that(log.ops[11] == 'restore', 'trailing restore');

  // Empty stream, 0-pt polyline, and -0.0 non-negative float are valid.
  c.that(NvDrawList.validate(_words(<int>[0])) == null, 'empty stream valid');
  c.that(
    NvDrawList.validate(_words(<int>[1, NvDrawList.opStrokePolyline, _f32(-0.0), 0, 0])) == null,
    '0-pt polyline with -0.0 width valid',
  );
  c.that(
    NvDrawList.validate(_words(<int>[1, NvDrawList.opFillRect, _f32(-1.0), _f32(-2.0), _f32(-3.0), _f32(-4.0), 0])) == null,
    'negative rect coords valid',
  );

  // Truncation, trailing, non-4B lengths, limits, unknown opcodes, non-finite & negative floats.
  for (int cut = 0; cut < all8.length; cut++) {
    c.eq(NvDrawList.validate(Uint8List.sublistView(all8, 0, cut)), NvDrawListError.truncated, 'cut $cut');
  }
  for (int extra = 1; extra <= 4; extra++) {
    final Uint8List withExtra = Uint8List(all8.length + extra)..setRange(0, all8.length, all8);
    c.eq(NvDrawList.validate(withExtra), NvDrawListError.trailingBytes, 'trailing $extra');
  }
  c.eq(NvDrawList.validate(_words(<int>[NvDrawList.maxDrawOps + 1])), NvDrawListError.opCountExceedsLimit, 'op limit');
  c.eq(NvDrawList.validate(_words(<int>[0xFFFFFFFF])), NvDrawListError.opCountExceedsLimit, 'u32 max op limit');
  c.eq(NvDrawList.validate(_words(<int>[1, 0])), NvDrawListError.unknownOpcode, 'opcode 0');
  c.eq(NvDrawList.validate(_words(<int>[1, 9])), NvDrawListError.unknownOpcode, 'opcode 9');
  c.eq(NvDrawList.validate(_words(<int>[1, 0x00010001])), NvDrawListError.unknownOpcode, 'high-bit opcode');
  c.eq(
    NvDrawList.validate(_words(<int>[1, NvDrawList.opStrokePolyline, _f32(1.0), 0, NvDrawList.maxPolylinePoints + 1])),
    NvDrawListError.sliceLenExceedsLimit,
    'polyline limit',
  );
  c.eq(
    NvDrawList.validate(_words(<int>[1, NvDrawList.opFillRect, _f32(double.nan), 0, 0, 0, 0])),
    NvDrawListError.nonFiniteFloat,
    'NaN rect',
  );
  c.eq(
    NvDrawList.validate(_words(<int>[1, NvDrawList.opFillCircle, 0, 0, _f32(double.negativeInfinity), 0])),
    NvDrawListError.nonFiniteFloat,
    '-Inf radius is nonFiniteFloat',
  );
  c.eq(
    NvDrawList.validate(_words(<int>[1, NvDrawList.opFillRoundedRect, 0, 0, _f32(10.0), _f32(10.0), _f32(-0.5), 0])),
    NvDrawListError.negativeFloat,
    'negative rounded rect radius',
  );
  c.eq(
    NvDrawList.validate(_words(<int>[1, NvDrawList.opFillCircle, 0, 0, _f32(-1.0), 0])),
    NvDrawListError.negativeFloat,
    'negative circle radius',
  );
  c.eq(
    NvDrawList.validate(_words(<int>[1, NvDrawList.opStrokeLine, 0, 0, _f32(1.0), _f32(1.0), _f32(-0.25), 0])),
    NvDrawListError.negativeFloat,
    'negative line width',
  );
  c.eq(
    NvDrawList.validate(_words(<int>[1, NvDrawList.opStrokePolyline, _f32(-2.0), 0, 0])),
    NvDrawListError.negativeFloat,
    'negative polyline width',
  );

  // Malformed second op triggers zero callbacks.
  final _LogSink zero = _LogSink();
  c.eq(
    NvDrawList.decode(_words(<int>[2, NvDrawList.opClear, 1, NvDrawList.opFillCircle, 0, 0, _f32(-1.0), 0]), zero),
    NvDrawListError.negativeFloat,
    'bad second op rejected',
  );
  c.eq(zero.ops.length, 0, 'zero callbacks on malformed stream');

  // 66 nested clips + 2 restores + clear: 2 restores absorb overflow, 64 unwind after clear.
  final List<int> deepWords = <int>[NvDrawList.maxClipDepth + 2 + 2 + 1];
  for (int i = 0; i < NvDrawList.maxClipDepth + 2; i++) {
    deepWords.addAll(<int>[NvDrawList.opClipRect, _f32(0.0), _f32(0.0), _f32(10.0), _f32(10.0)]);
  }
  deepWords.addAll(<int>[NvDrawList.opRestoreClip, NvDrawList.opRestoreClip, NvDrawList.opClear, 7]);
  final _LogSink deepLog = _LogSink();
  c.that(NvDrawList.decode(_words(deepWords), deepLog) == null, '66 clips + 2 restores valid');
  c.eq(deepLog.ops.length, NvDrawList.maxClipDepth * 2 + 1, '64 clips + 1 clear + 64 unwind restores');
  c.eq(deepLog.ops[NvDrawList.maxClipDepth], 'clear:7', '2 overflow restores do not pop clip #64');

  // Throwing sink still unwinds all already-opened clips via finally.
  final Uint8List twoClips = _words(<int>[
    3,
    NvDrawList.opRestoreClip,
    NvDrawList.opClipRect, _f32(1.0), _f32(2.0), _f32(3.0), _f32(4.0),
    NvDrawList.opClipRect, _f32(1.0), _f32(2.0), _f32(3.0), _f32(4.0),
  ]);
  final _ThrowingClipSink throwing = _ThrowingClipSink();
  bool caught = false;
  try {
    NvDrawList.decode(twoClips, throwing);
  } on StateError {
    caught = true;
  }
  c.that(caught, 'sink exception propagates');
  c.eq(throwing.ops.length, 4, '2 clips + 2 unwind restores');
  c.eq(throwing.ops[2], 'restore', 'first unwind restore');
  c.eq(throwing.ops[3], 'restore', 'second unwind restore');

  // Throw while overflowed (depth == 64, overflow == 2): exactly 64 restores unwind, NOT 66.
  final List<int> overflowThrowWords = <int>[NvDrawList.maxClipDepth + 2 + 1];
  for (int i = 0; i < NvDrawList.maxClipDepth + 2; i++) {
    overflowThrowWords.addAll(<int>[NvDrawList.opClipRect, _f32(0.0), _f32(0.0), _f32(10.0), _f32(10.0)]);
  }
  overflowThrowWords.addAll(<int>[NvDrawList.opClear, 99]);
  final _ThrowingClearSink overflowSink = _ThrowingClearSink();
  bool overflowCaught = false;
  try {
    NvDrawList.decode(_words(overflowThrowWords), overflowSink);
  } on StateError {
    overflowCaught = true;
  }
  c.that(overflowCaught, 'overflowed clear exception propagates');
  c.eq(overflowSink.ops.length, NvDrawList.maxClipDepth + 1 + NvDrawList.maxClipDepth,
      '64 clips + 1 clear + exact 64 unwind restores (not 66)');
  c.eq(overflowSink.ops[NvDrawList.maxClipDepth], 'clear:99', 'clear ran at live depth 64');
  int unwindRestores = 0;
  for (int i = NvDrawList.maxClipDepth + 1; i < overflowSink.ops.length; i++) {
    if (overflowSink.ops[i] == 'restore') {
      unwindRestores++;
    }
  }
  c.eq(unwindRestores, NvDrawList.maxClipDepth, 'exact 64 restores unwound while overflow == 2');
}
