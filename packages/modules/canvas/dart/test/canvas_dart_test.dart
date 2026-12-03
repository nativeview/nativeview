import 'dart:typed_data';

import 'package:nve_canvas_dart/nve_canvas_dart.dart';
import 'package:nve_host/nve_host.dart';
import 'package:test/test.dart';

void main() {
  test('generated CanvasTable metadata matches nve.canvas and NveDrawList.kind', () {
    expect(NveCanvasTables.all, hasLength(1));
    expect(nveCanvasTables.single.name, 'nve.canvas');
    expect(CanvasTable.key, Key64.of('nve.canvas'));
    expect(CanvasTable.drawListResourceKind, NveDrawList.kind);
    expect(drawListResourceKind, NveDrawList.kind);
    for (final f in nveCanvasTables.single.fields) {
      expect(f.fits(CanvasTable.words), isTrue);
    }

    final words = ByteData(CanvasTable.words * 4);
    for (var i = 0; i < CanvasTable.words; i++) {
      words.setUint32(i * 4, CanvasTable.defaults[i], Endian.little);
    }
    words
      ..setUint32(CanvasTable.drawList.word * 4, 11, Endian.little)
      ..setUint32(CanvasTable.generation.word * 4, 3, Endian.little);
    final reader = TableReader(key: CanvasTable.key, slot: 0, words: CanvasTable.words, rowCount: 1, rows: words);
    expect(reader.resource(0, CanvasTable.drawList), 11);
    expect(reader.u32(0, CanvasTable.generation), 3);
  });

  test('validateNveDrawList validates empty and rejects truncated buffers', () {
    final empty = validateNveDrawList(Uint8List(4));
    expect(empty.isOk, isTrue);
    expect(empty.opCount, 0);
    expect(validateNveDrawList(Uint8List(2)).errorCode, NveDrawListErrorCode.truncated);
  });
}
