import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';

import 'bin_codec_suite.dart' show fromHex;
import 'check.dart';
import 'flat_record_vectors.generated.dart';

/// `HEX` or `HEX+HEX*N` (the second part N times).
Uint8List _blob(String text) {
  final plus = text.indexOf('+');
  if (plus < 0) return fromHex(text);
  final star = text.indexOf('*');
  final out = BytesBuilder()..add(fromHex(text.substring(0, plus)));
  final unit = fromHex(text.substring(plus + 1, star));
  for (var n = int.parse(text.substring(star + 1)); n > 0; n--) {
    out.add(unit);
  }
  return out.toBytes();
}

List<int> _words(String text) {
  final bytes = _blob(text);
  final data = ByteData.sublistView(bytes);
  return List<int>.generate(bytes.length ~/ 4, (i) => data.getUint32(i * 4, Endian.little));
}

/// The generated flat record readers against the verdicts and values of the Rust reader.
void runFlatRecords(Check c) {
  for (final record in flatRecordVectors) {
    c.that(record.vectors.length > 50, '${record.kind} has vectors');
    for (final line in record.vectors) {
      final [name, bytes, values] = line.split('|');
      // In the middle of a larger, unaligned buffer.
      final blob = _blob(bytes);
      final buffer = Uint8List(blob.length + 5)..setAll(1, blob);
      final read = record.read(Uint8List.sublistView(buffer, 1, 1 + blob.length));
      if (values == 'reject') {
        c.that(read == null, '${record.kind} rejects $name');
      } else {
        c.listEq(read, _words(values), '${record.kind}: $name');
      }
    }
  }
  c.eq(NvMaskImageView.resourceKind, VisualTable.maskImageResourceKind, 'mask kind');
  c.eq(NvBoxShadowsView.resourceKind, VisualTable.boxShadowsResourceKind, 'shadows kind');
  c.eq(NvFilterListView.resourceKind, VisualTable.filterResourceKind, 'filter kind');

  final shadows = NvBoxShadowsView.tryDecode(encodeBoxShadows(const <NvBoxShadow>[
    NvBoxShadow(offsetX: 2, offsetY: 4, blurRadius: 8, spreadRadius: 1, color: 0x80112233),
    NvBoxShadow(offsetX: -1, blurRadius: 1e6, spreadRadius: -2, color: 0xFF445566, inset: true),
  ]));
  c.eq(shadows?.shadowCount, 2, 'encoded shadows');
  c.eq(shadows?.shadowOffsetY(0), 4.0, 'shadow 0 offsetY');
  c.eq(shadows?.shadowInset(0), false, 'shadow 0 is outer');
  c.eq(shadows?.shadowBlurRadius(1), 256.0, 'shadow 1 blur is bounded');
  c.eq(shadows?.shadowInset(1), true, 'shadow 1 is inset');
  for (final i in const <int>[-1, 2, 0x7FFFFFFF, -0x80000000]) {
    c.eq(shadows?.shadowColor(i), 0, 'shadow $i reads zero');
    c.eq(shadows?.shadowBlurRadius(i), 0.0, 'blur of shadow $i reads zero');
    c.eq(shadows?.shadowInset(i), false, 'inset of shadow $i reads false');
  }

  final words = ByteData(26 * 4)
    ..setUint32(4, 1, Endian.little)
    ..setUint32(8, 4, Endian.little)
    ..setUint32(16, 1, Endian.little);
  for (var k = 0; k < 20; k++) {
    words.setFloat32(20 + k * 4, k + 1.0, Endian.little);
  }
  final filter = NvFilterListView.tryDecode(Uint8List.sublistView(words));
  c.eq(filter?.stageF(0, 0), 1.0, 'first value');
  c.eq(filter?.stageF(0, 19), 20.0, 'last value');
  for (final k in const <int>[-1, 20, 0x7FFFFFFF]) {
    c.eq(filter?.stageF(0, k), 0.0, 'value $k reads zero');
  }
  c.eq(filter?.stageF(-1, 1), 0.0, 'value of stage -1 reads zero');
  c.eq(filter?.stageF(1, 0), 0.0, 'value of stage 1 reads zero');
}
