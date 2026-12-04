import 'dart:typed_data';

import 'package:nve_host/nve_host.dart';
import 'package:nve_toggle_dart/nve_toggle_dart.dart';
import 'package:test/test.dart';

void main() {
  test('ToggleTable generated mirror reads defaults and authored fields', () {
    expect(NveToggleTables.all, hasLength(1));
    expect(ToggleTable.key, constId('nve.toggle'));
    expect(ToggleTable.dense, isFalse);

    final words = Uint32List.fromList(<int>[
      ...ToggleTable.defaults,
      // row 1: checked=1 (bit 0), disabled=1 (bit 1), tint present=1 (bit 2), valWord=3
      0x7, 0, 0, 0xFF59C734,
    ]);
    final table = TableReader.sparse(
      key: ToggleTable.key,
      slot: 20,
      words: ToggleTable.words,
      rows: ByteData.sublistView(words),
      owners: const <int>[1, 2],
    );

    expect(table.boolean(0, ToggleTable.checked), isFalse);
    expect(table.boolean(0, ToggleTable.disabled), isFalse);
    expect(table.optColor(0, ToggleTable.tint), isNull);

    expect(table.boolean(1, ToggleTable.checked), isTrue);
    expect(table.boolean(1, ToggleTable.disabled), isTrue);
    final tint = table.optColor(1, ToggleTable.tint)!;
    expect((tint.r, tint.g, tint.b, tint.a), (0x34, 0xC7, 0x59, 0xFF));
  });
}
