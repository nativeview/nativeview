import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';

import 'check.dart';

/// [FieldWrite] is the inverse of the [TableReader] getters for every encoding, and
/// [SceneBuilder] publishes a frame the validating [SceneReader] accepts and reads back.
void runSceneBuilder(Check c) {
  _fieldWrite(c);
  _builder(c);
}

TableReader _one(Uint32List row) =>
    TableReader(key: const Key64(1, 0), slot: 0, words: row.length, rowCount: 1, rows: ByteData.sublistView(row));

void _fieldWrite(Check c) {
  final row = Uint32List(4)..fillRange(0, 4, 0xFFFFFFFF);
  final mid = FieldSpec(0, FieldKind.u32, shift: 4, bits: 8);
  mid.write(row, 0x1A5);
  c.eq(row[0], 0xFFFFFA5F, 'write keeps the bits outside the field and truncates the value to its width');
  c.eq(_one(row).u32(0, mid), 0xA5, 'write round-trips through TableReader.u32');
  final full = FieldSpec(1, FieldKind.i32);
  full.write(row, -2);
  c.eq(_one(row).i32(0, full), -2, 'a 32-bit field stores negative VM ints as two\'s complement');

  final f = FieldSpec(2, FieldKind.f32);
  f.writeF32(row, -1.5);
  c.eq(_one(row).f32(0, f), -1.5, 'writeF32 round-trips');

  final len = FieldSpec(3, FieldKind.length);
  len.writeLength(row, 50, percent: true);
  c.eq(_one(row).length(0, len), const LengthValue(LengthUnit.percent, 50), 'writeLength tags percent');
  len.writeLength(row, 12.5);
  c.eq(_one(row).length(0, len), const LengthValue(LengthUnit.points, 12.5), 'writeLength tags points');

  final wide = Uint32List(4);
  final i64 = FieldSpec(0, FieldKind.i64, bits: 64);
  i64.writeI64(wide, -1700000000123);
  c.eq(_one(wide).i64(0, i64), -1700000000123, 'writeI64 round-trips a negative 64-bit value');
  final span = FieldSpec(2, FieldKind.str, bits: 64);
  span.writeSpan(wide, 7, 3);
  c.listEq(wide.sublist(2), <int>[7, 3], 'writeSpan stores (offset, length)');

  final opt = Uint32List(3);
  final bit0 = FieldSpec(0, FieldKind.i32, shift: 1, bits: 17, opt: OptEncoding.bit0Present);
  final plus = FieldSpec(0, FieldKind.enumeration, shift: 25, bits: 2, opt: OptEncoding.plusOne);
  final wideBit = FieldSpec(1, FieldKind.color, shift: 3, bits: 1, opt: OptEncoding.wideBit, valWord: 2);
  bit0.writeOpt(opt, 9);
  plus.writeOpt(opt, 2);
  wideBit.writeOpt(opt, 0x11223344);
  c.eq(_one(opt).optU32(0, bit0), 9, 'bit0Present present');
  c.eq(_one(opt).optEnumValue(0, plus), 2, 'plusOne present');
  c.eq(_one(opt).optColor(0, wideBit)?.packed, 0x11223344, 'wideBit present carries its value word');
  bit0.writeOpt(opt, null);
  plus.writeOpt(opt, null);
  wideBit.writeOpt(opt, null);
  c.eq(_one(opt).optU32(0, bit0), null, 'bit0Present cleared');
  c.eq(_one(opt).optEnumValue(0, plus), null, 'plusOne cleared');
  c.eq(_one(opt).optColor(0, wideBit), null, 'wideBit cleared');
  c.listEq(opt, <int>[0, 0, 0], 'clearing every optional leaves an all-zero row');
  c.throwsA<UnsupportedError>(
      () => FieldSpec(0, FieldKind.length, opt: OptEncoding.tagXor).writeOpt(opt, 1), 'tagXor has no integer encoding');
}

void _builder(Check c) {
  const custom = TableShape(Key64(0xC0FFEE, 0), 2, true, <int>[0, 0]);
  final label = FieldSpec(0, FieldKind.str, bits: 64);
  final b = SceneBuilder();
  final root = b.addNode(0, 0, 200, 100);
  final a = b.addNode(10, 20, 30, 40, parent: root);
  final z = b.addNode(50, 20, 30, 40, parent: root);
  b
    ..bits(visualShape, root, VisualTable.background, 0xFF112233)
    ..primary(custom, a)
    ..str(custom, a, label, 'héllo')
    ..f32(typographyShape, z, TypographyTable.fontSize, 18)
    ..explicit(typographyShape, z, <FieldSpec>[TypographyTable.fontSize])
    ..layoutDirection(z, nvLayoutDirRtl);
  final s = b.build(frameId: const Key64(7, 0), sceneEpoch: 3, dirtyResources: const <int>[5]);

  c.eq(s.nodeCapacity, 4, 'sentinel + three nodes');
  c.listEq(s.children(root).toList(), <int>[a, z], 'children in insertion order');
  c.eq(s.parentId(z), root, 'parent row');
  c.listEq(<double>[s.x(a), s.y(a), s.width(a), s.height(a)], <double>[10, 20, 30, 40], 'layout rect');
  final customTable = s.findTable(custom.key)!;
  c.eq(s.primarySlot(a), customTable.slot, 'primary() points the node at its table slot');
  c.eq(s.primarySlot(root), primarySlotNone, 'nodes without primary() have none');
  c.eq(s.str(customTable, s.rowOf(customTable, a), label), 'héllo', 'str() writes UTF-8 into the text slab');
  c.eq(s.rowOf(customTable, root), -1, 'sparse tables hold only touched nodes');
  final visual = s.findTable(VisualTable.key)!;
  c.eq(visual.slot, 0, 'tables take slots in first-use order');
  c.eq(visual.color(s.rowOf(visual, root), VisualTable.background).packed, 0xFF112233, 'visual row');
  final typo = s.findTable(TypographyTable.key)!;
  final zRow = s.rowOf(typo, z);
  c.eq(typo.f32(zRow, TypographyTable.fontSize), 18.0, 'typography row');
  c.that(typo.isExplicit(zRow, TypographyTable.fontSize), 'explicit() marks the override');
  c.that(!typo.isExplicit(zRow, TypographyTable.color), 'explicit() marks only the listed fields');
  c.eq(s.facts.layoutDirection[z], nvLayoutDirRtl, 'layout direction fact');
  c.eq(s.frameId, const Key64(7, 0), 'frame id');
  c.eq(s.sceneEpoch, 3, 'scene epoch');
}
