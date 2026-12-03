import 'dart:typed_data';

import 'package:nve_host/nve_host.dart';
import 'package:nve_svg_dart/nve_svg_dart.dart';
import 'package:test/test.dart';

void main() {
  test('generated SvgTable metadata matches nve.svg and NveSvgPicture.kind', () {
    expect(NveSvgTables.all, hasLength(1));
    expect(nveSvgTables.single.name, 'nve.svg');
    expect(SvgTable.key, Key64.of('nve.svg'));
    expect(SvgTable.pictureResourceKind, NveSvgPicture.kind);
    expect(svgPictureResourceKind, NveSvgPicture.kind);
    for (final f in nveSvgTables.single.fields) {
      expect(f.fits(SvgTable.words), isTrue);
    }

    final words = ByteData(SvgTable.words * 4);
    for (var i = 0; i < SvgTable.words; i++) {
      words.setUint32(i * 4, SvgTable.defaults[i], Endian.little);
    }
    words
      ..setUint32(SvgTable.picture.word * 4, 7, Endian.little)
      ..setUint32(SvgTable.tint.word * 4, 1 << SvgTable.tint.shift, Endian.little)
      ..setUint32(SvgTable.tint.valWord * 4, 0xFF112233, Endian.little);
    final reader = TableReader(key: SvgTable.key, slot: 0, words: SvgTable.words, rowCount: 1, rows: words);
    expect(reader.resource(0, SvgTable.picture), 7);
    expect(reader.optColor(0, SvgTable.tint)?.packed, 0xFF112233);
  });

  test('nveSvgResolvePaint and nveSvgViewBoxTransform match Rust nve_svg', () {
    for (final (tintA, alpha, want) in [
      (204, 153, 122),
      (255, 153, 153),
      (204, 255, 204),
      (255, 0, 0),
      (0, 255, 0),
      (128, 128, 64),
      (128, 129, 65),
      (3, 128, 2),
      (254, 1, 1),
    ]) {
      final tint = 0x00C06020 | tintA << 24;
      expect(nveSvgResolvePaint(alpha << 24, currentColor: true, tint: tint), 0x00C06020 | want << 24);
      expect(nveSvgResolvePaint(0xFF | alpha << 24, currentColor: false, tint: tint), 0xFF | alpha << 24);
    }
    expect(nveSvgResolvePaint(77 << 24, currentColor: true), 77 << 24);
    expect(nveSvgViewBoxTransform(10, -4, 20, 10, 100, 30), (3.0, -10.0, 12.0));
    expect(nveSvgViewBoxTransform(10, -4, 20, 10, 40, 400), (2.0, -20.0, 198.0));
    expect(nveSvgViewBoxTransform(10, -4, 20, 10, 0, 10), isNull);
    expect(nveSvgViewBoxTransform(10, -4, 20, 10, double.nan, 10), isNull);
  });
}
