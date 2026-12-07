import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_toggle_dart/nativeview_toggle_dart.dart';

/// Minimal zero-dependency assertion recorder (runs on both Dart VM and `dart2js`).
final class ToggleCheck {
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

void runToggleSuite(ToggleCheck c) {
  c.eq(NvToggleTables.all.length, 1, 'NvToggleTables.all length');
  c.eq(ToggleTable.key, constId('nv.toggle'), 'ToggleTable.key');
  c.eq(ToggleTable.dense, false, 'ToggleTable is sparse');

  final row1 = List<int>.filled(ToggleTable.words, 0);
  row1[ToggleTable.checked.word] |= 1 << ToggleTable.checked.shift;
  row1[ToggleTable.disabled.word] |= 1 << ToggleTable.disabled.shift;
  row1[ToggleTable.tint.word] |= 1 << ToggleTable.tint.shift;
  row1[ToggleTable.tint.valWord] = 0xFF59C734;
  final words = Uint32List.fromList(<int>[
    ...ToggleTable.defaults,
    ...row1,
  ]);
  final table = TableReader.sparse(
    key: ToggleTable.key,
    slot: 20,
    words: ToggleTable.words,
    rows: ByteData.sublistView(words),
    owners: const <int>[1, 2],
  );

  c.eq(table.boolean(0, ToggleTable.checked), false, 'default checked');
  c.eq(table.boolean(0, ToggleTable.disabled), false, 'default disabled');
  c.eq(table.optColor(0, ToggleTable.tint), null, 'default tint null');

  c.eq(table.boolean(1, ToggleTable.checked), true, 'authored checked');
  c.eq(table.boolean(1, ToggleTable.disabled), true, 'authored disabled');
  final tint = table.optColor(1, ToggleTable.tint);
  c.that(tint != null, 'authored tint present');
  if (tint != null) {
    c.eq(tint.r, 0x34, 'tint.r');
    c.eq(tint.g, 0xC7, 'tint.g');
    c.eq(tint.b, 0x59, 'tint.b');
    c.eq(tint.a, 0xFF, 'tint.a');
  }
}
