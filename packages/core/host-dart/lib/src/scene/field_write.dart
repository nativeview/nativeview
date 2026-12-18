/// Writes typed values into one word-table row: the inverse of [FieldSpec.extract], shared by
/// in-memory scene authors ([SceneBuilder], showcase stages, tests).
library;

import 'dart:typed_data';

import '../codec/key64.dart';
import '../generated/nv_abi_const.generated.dart' show nvLengthTagMask, nvLengthTagPercent, nvLengthTagPoints;
import 'table_reader.dart';

extension FieldWrite on FieldSpec {
  /// Stores the low [bits] of [value] at `[word, shift]`, keeping the row's other bits.
  void write(Uint32List row, int value) {
    final mask = bits >= 32 ? 0xFFFFFFFF : ((1 << bits) - 1) << shift;
    row[word] = (row[word] & ~mask & 0xFFFFFFFF) | ((value << shift) & mask);
  }

  /// Stores [value] as IEEE binary32 bits.
  void writeF32(Uint32List row, double value) => write(row, f32ToBits(value));

  /// Stores a `Length` (f32 bits with the unit tag in the low two bits: points or percent).
  void writeLength(Uint32List row, double value, {bool percent = false}) =>
      write(row, (f32ToBits(value) & ~nvLengthTagMask) | (percent ? nvLengthTagPercent : nvLengthTagPoints));

  /// Stores a two-word signed 64-bit integer (`FieldKind.i64`) in little-endian word order.
  void writeI64(Uint32List row, int value) {
    final b = Key64.fromInt(value);
    row[word] = b.lo;
    row[word + 1] = b.hi;
  }

  /// Stores a `str` field's `(offset, length)` span into the scene text slab.
  void writeSpan(Uint32List row, int offset, int length) {
    row[word] = offset & 0xFFFFFFFF;
    row[word + 1] = length & 0xFFFFFFFF;
  }

  /// Stores an optional field encoded per [opt] (`null` clears it). `tagXor` fields carry a unit
  /// tag and have no plain-integer encoding.
  void writeOpt(Uint32List row, int? value) {
    switch (opt) {
      case OptEncoding.required:
      case OptEncoding.zeroNiche:
        write(row, value ?? 0);
      case OptEncoding.bit0Present:
        write(row, value == null ? 0 : (value << 1) | 1);
      case OptEncoding.plusOne:
        write(row, value == null ? 0 : value + 1);
      case OptEncoding.wideBit:
        write(row, value == null ? 0 : 1);
        row[valWord] = (value ?? 0) & 0xFFFFFFFF;
      case OptEncoding.tagXor:
        throw UnsupportedError('tagXor fields carry a unit tag; encode the Length / GridLine word directly');
    }
  }
}
