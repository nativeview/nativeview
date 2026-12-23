// VM-only FFI tests for `HybridArena`, `NvValueTree`, and multi-Option argument scoping.
import 'dart:convert' show utf8;
import 'dart:ffi' as ffi;
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_host/ffi.dart';

import 'check.dart';

/// Synthetic POD optional struct matching codegen's `_NvHybridOptU64` layout.
final class _OptU64 extends ffi.Struct {
  @ffi.Bool()
  external bool isSome;

  @ffi.Uint64()
  external int value;
}

/// Synthetic POD optional struct matching codegen's `_NvHybridOptBool` layout.
final class _OptBool extends ffi.Struct {
  @ffi.Bool()
  external bool isSome;

  @ffi.Bool()
  external bool value;
}

String _readNvStr(NvStrSlice s) {
  if (s.len == 0) {
    return '';
  }
  return decodeUtf8PreserveBom(s.ptr.asTypedList(s.len));
}

bool _sameBytes(List<int> a, List<int> b) {
  if (a.length != b.length) {
    return false;
  }
  for (var i = 0; i < a.length; i++) {
    if (a[i] != b[i]) {
      return false;
    }
  }
  return true;
}

void runHybridFfi(Check c) {
  _testArenaLifecycleAndUtf8(c);
  _testValueTreeAllTagsAndDepth(c);
  _testMultiOptionMethodScoping(c);
}

void _testArenaLifecycleAndUtf8(Check c) {
  late HybridArena escaped;
  final result = HybridArena.using<int>((arena) {
    escaped = arena;
    final p1 = arena.allocBytes(7, align: 8);
    final p2 = arena.allocBytes(16, align: 8);
    c.eq(p1.address % 8, 0, 'first allocation 8-byte aligned');
    c.eq(p2.address % 8, 0, 'second allocation 8-byte aligned');
    // Force multi-chunk growth with an allocation larger than the initial slab.
    final big = arena.allocBytes(8192, align: 8);
    c.eq(big.address % 8, 0, 'large chunk allocation 8-byte aligned');
    c.that(arena.allocatedChunkCount >= 2, 'arena chained a second chunk');

    // Empty slices produce nullptr + len 0.
    final emptyStr = arena.strSlice('');
    c.eq(emptyStr.ptr, ffi.nullptr, 'empty strSlice ptr is nullptr');
    c.eq(emptyStr.len, 0, 'empty strSlice len is 0');
    final emptyBuf = arena.bufferSlice(const <int>[]);
    c.eq(emptyBuf.ptr, ffi.nullptr, 'empty bufferSlice ptr is nullptr');
    c.eq(emptyBuf.len, 0, 'empty bufferSlice len is 0');
    final emptyStrBuf = arena.bufferSlice('');
    c.eq(emptyStrBuf.ptr, ffi.nullptr, 'empty String bufferSlice ptr is nullptr');
    c.eq(emptyStrBuf.len, 0, 'empty String bufferSlice len is 0');

    // bufferSlice accepts String directly (single-pass UTF-8 into arena), Uint8List, and List<int>.
    const strBytesPayload = 'account:alice 🌍 café';
    final sBuf = arena.bufferSlice(strBytesPayload);
    c.eq(utf8.decode(sBuf.ptr.asTypedList(sBuf.len)), strBytesPayload, 'bufferSlice String utf8+emoji');
    final nulBuf = arena.bufferSlice('a\u0000b');
    c.that(_sameBytes(nulBuf.ptr.asTypedList(nulBuf.len), <int>[0x61, 0x00, 0x62]), 'bufferSlice String embedded NUL');
    c.throwsA<BinCodecException>(() => arena.bufferSlice('\uD800'), 'bufferSlice rejects a lone surrogate');
    final longStr = 'é' * 5000;
    final longBuf = arena.bufferSlice(longStr);
    c.eq(longBuf.len, 10000, 'bufferSlice large String byte len');
    c.eq(utf8.decode(longBuf.ptr.asTypedList(longBuf.len)), longStr, 'bufferSlice large String content');
    final u8Buf = arena.bufferSlice(Uint8List.fromList(<int>[7, 8, 9]));
    c.that(_sameBytes(u8Buf.ptr.asTypedList(u8Buf.len), <int>[7, 8, 9]), 'bufferSlice Uint8List');
    c.throwsA<ArgumentError>(() => arena.bufferSlice(123), 'bufferSlice rejects int');

    // BOM + emoji UTF-8 encoding preserves leading U+FEFF cleanly.
    const rich = '\uFEFFhéllo 🚀 \u{10FFFF}';
    final s = arena.strSlice(rich);
    c.eq(_readNvStr(s), rich, 'strSlice preserves BOM and emoji');

    // Lone surrogates are rejected with BinCodecException(invalidUtf8).
    final err = c.throwsA<BinCodecException>(() => arena.strSlice('\uD800'), 'strSlice lone surrogate');
    c.eq(err?.kind, BinErrorKind.invalidUtf8, 'lone surrogate error kind');
    return 42;
  }, initialChunkBytes: 256);

  c.eq(result, 42, 'HybridArena.using returns value');
  c.that(escaped.isDisposed, 'arena disposed after using()');
  c.eq(escaped.allocatedChunkCount, 0, 'all chunks freed after using()');
  c.throwsA<StateError>(() => escaped.allocBytes(8), 'use-after-dispose rejected');

  // Exception inside HybridArena.using still disposes all slabs.
  late HybridArena failedArena;
  c.throwsA<FormatException>(
    () => HybridArena.using<void>((arena) {
      failedArena = arena;
      arena.allocBytes(512);
      throw const FormatException('boom');
    }),
    'exception propagates from HybridArena.using',
  );
  c.that(failedArena.isDisposed, 'arena disposed on exception');
  c.eq(failedArena.allocatedChunkCount, 0, 'chunks freed on exception');
}

void _testValueTreeAllTagsAndDepth(Check c) {
  final minI64 = const Key64(0, 0x80000000).toSignedInt();
  final maxI64 = const Key64(0xFFFFFFFF, 0x7FFFFFFF).toSignedInt();

  // Exercise every NvValueTag (null, bool, i64, f64, str, bytes, array, map) + empty collections.
  final sampleObject = <String, Object?>{
    'null': null,
    'boolTrue': true,
    'boolFalse': false,
    'intZero': 0,
    'intNeg': -123456,
    'intMin': minI64,
    'intMax': maxI64,
    'floatVal': 3.25,
    'floatNegZero': -0.0,
    'strEmpty': '',
    'strEmoji': '\uFEFFhéllo 🚀 \u{10FFFF}',
    'bytesEmpty': Uint8List(0),
    'bytesRaw': Uint8List.fromList(<int>[0x00, 0x7F, 0x80, 0xFF]),
    'listEmpty': <Object?>[],
    'mapEmpty': <String, Object?>{},
    'nestedList': <Object?>[
      null,
      true,
      99,
      -1.5,
      'elem',
      Uint8List.fromList(<int>[1, 2]),
      <Object?>['deep'],
      <String, Object?>{'k': 'v'},
    ],
    'nestedMap': <String, Object?>{
      '🚀': <Object?>[10, 20],
      'sub': <String, Object?>{'flag': false},
    },
  };
  final dv = DynamicValue.fromObject(sampleObject);

  HybridArena.using<void>((arena) {
    final fromDyn = NvValueTree.fromDynamic(arena, dv);
    final fromObj = NvValueTree.fromObject(arena, sampleObject);
    final fromRdr = NvValueTree.fromReader(arena, BinReader(dv.bytes));

    for (final (label, tree) in <(String, NvValueTree)>[
      ('fromDynamic', fromDyn),
      ('fromObject', fromObj),
      ('fromReader', fromRdr),
    ]) {
      final root = tree.root;
      c.eq(root.tag, NvValueTag.map.code, '$label root tag is MAP (never BYTES)');
      final map = root.data.mapVal;
      c.eq(map.len, sampleObject.length, '$label map length');

      // Index entries by key to inspect raw C-ABI NvValue tags directly.
      final byKey = <String, NvValue>{};
      for (var i = 0; i < map.len; i++) {
        byKey[_readNvStr(map.ptr[i].key)] = map.ptr[i].value;
      }
      c.eq(byKey['null']!.tag, NvValueTag.nullValue.code, '$label null tag');
      c.eq(byKey['boolTrue']!.tag, NvValueTag.boolValue.code, '$label boolTrue tag');
      c.eq(byKey['boolTrue']!.data.boolVal, 1, '$label boolTrue val');
      c.eq(byKey['boolFalse']!.data.boolVal, 0, '$label boolFalse val');
      c.eq(byKey['intMin']!.tag, NvValueTag.i64.code, '$label intMin tag');
      c.eq(byKey['intMin']!.data.i64Val, minI64, '$label intMin val');
      c.eq(byKey['intMax']!.data.i64Val, maxI64, '$label intMax val');
      c.eq(byKey['floatVal']!.tag, NvValueTag.f64.code, '$label floatVal tag');
      c.eq(byKey['floatVal']!.data.f64Val, 3.25, '$label floatVal val');
      c.that(byKey['floatNegZero']!.data.f64Val.isNegative, '$label -0.0 sign preserved');
      c.eq(byKey['strEmpty']!.tag, NvValueTag.str.code, '$label strEmpty tag');
      c.eq(byKey['strEmpty']!.data.strVal.ptr, ffi.nullptr, '$label strEmpty nullptr');
      c.eq(byKey['strEmpty']!.data.strVal.len, 0, '$label strEmpty len');
      c.eq(byKey['strEmoji']!.tag, NvValueTag.str.code, '$label strEmoji tag');
      c.eq(_readNvStr(byKey['strEmoji']!.data.strVal), '\uFEFFhéllo 🚀 \u{10FFFF}', '$label strEmoji text');
      c.eq(byKey['bytesEmpty']!.tag, NvValueTag.bytes.code, '$label bytesEmpty tag');
      c.eq(byKey['bytesEmpty']!.data.bytesVal.ptr, ffi.nullptr, '$label bytesEmpty nullptr');
      c.eq(byKey['bytesRaw']!.tag, NvValueTag.bytes.code, '$label bytesRaw tag');
      c.that(
        _sameBytes(
          byKey['bytesRaw']!.data.bytesVal.ptr.asTypedList(byKey['bytesRaw']!.data.bytesVal.len),
          <int>[0x00, 0x7F, 0x80, 0xFF],
        ),
        '$label bytesRaw contents',
      );
      c.eq(byKey['listEmpty']!.tag, NvValueTag.array.code, '$label listEmpty tag');
      c.eq(byKey['listEmpty']!.data.arrayVal.ptr, ffi.nullptr, '$label listEmpty nullptr');
      c.eq(byKey['listEmpty']!.data.arrayVal.len, 0, '$label listEmpty len');
      c.eq(byKey['mapEmpty']!.tag, NvValueTag.map.code, '$label mapEmpty tag');
      c.eq(byKey['mapEmpty']!.data.mapVal.ptr, ffi.nullptr, '$label mapEmpty nullptr');
      c.eq(byKey['mapEmpty']!.data.mapVal.len, 0, '$label mapEmpty len');
      c.eq(byKey['nestedList']!.tag, NvValueTag.array.code, '$label nestedList tag');
      c.eq(byKey['nestedList']!.data.arrayVal.len, 8, '$label nestedList len');
      c.eq(byKey['nestedMap']!.tag, NvValueTag.map.code, '$label nestedMap tag');

      // Round-trip back to DynamicValue must be byte-identical to `dv`.
      final rt = NvValueTree.toDynamicValue(root);
      c.eq(rt, dv, '$label toDynamicValue byte-identical round-trip');
    }

    // Depth limit: 64 passes, 65 fails on fromObject, fromReader, and embedded DynamicValue.
    Object? nestedList(int depth) {
      Object? cur;
      for (var i = 0; i < depth; i++) {
        cur = <Object?>[cur];
      }
      return cur;
    }

    final ok64 = NvValueTree.fromObject(arena, nestedList(binValueMaxDepth));
    c.eq(ok64.root.tag, NvValueTag.array.code, 'NvValueTree depth 64 succeeds');

    final e65Obj = c.throwsA<BinCodecException>(
      () => NvValueTree.fromObject(arena, nestedList(binValueMaxDepth + 1)),
      'NvValueTree.fromObject rejects depth 65',
    );
    c.eq(e65Obj?.kind, BinErrorKind.maxDepth, 'fromObject depth 65 error kind');

    final dv64 = DynamicValue.fromObject(nestedList(binValueMaxDepth));
    final e65Embed = c.throwsA<BinCodecException>(
      () => NvValueTree.fromObject(arena, <Object?>[dv64]),
      'NvValueTree.fromObject rejects nested DynamicValue past depth 64',
    );
    c.eq(e65Embed?.kind, BinErrorKind.maxDepth, 'nested DynamicValue depth 65 error kind');

    // Malformed reader input rejected by fromReader.
    final badTag = c.throwsA<BinCodecException>(
      () => NvValueTree.fromReader(arena, BinReader(Uint8List.fromList(<int>[99]))),
      'fromReader rejects invalid tag',
    );
    c.eq(badTag?.kind, BinErrorKind.invalidTag, 'fromReader invalid tag kind');

    // Unsupported object / non-String map key rejected cleanly.
    c.throwsA<ArgumentError>(() => NvValueTree.fromObject(arena, Object()), 'unsupported object');
    c.throwsA<ArgumentError>(
      () => NvValueTree.fromObject(arena, <Object?, Object?>{42: 'bad'}),
      'non-String map key',
    );
  });
}

/// Regression guard: encoding multiple `Option<T>` method arguments (POD + non-POD) in one
/// `HybridArena.using` scope produces independent slices and structs with zero shadowing.
void _testMultiOptionMethodScoping(Check c) {
  (bool, int, bool, bool, String?, List<int>?) encodeAndDecodeMultiOption(
    int? a,
    bool? b,
    String? s,
    List<int>? nums,
  ) {
    return HybridArena.using<(bool, int, bool, bool, String?, List<int>?)>((arena) {
      final opt0 = ffi.Struct.create<_OptU64>();
      if (a != null) {
        opt0
          ..isSome = true
          ..value = a;
      }
      final opt1 = ffi.Struct.create<_OptBool>();
      if (b != null) {
        opt1
          ..isSome = true
          ..value = b;
      }
      final w2 = BinWriter();
      {
        final ov = s;
        if (ov != null) {
          w2.writeStr(ov);
        } else {
          w2.writeNull();
        }
      }
      final arg2 = arena.bufferSlice(w2.bytes);

      final w3 = BinWriter();
      {
        final ov = nums;
        if (ov != null) {
          final arr = w3.beginArray(ov.length);
          for (final el in ov) {
            w3.writeI64(el);
          }
          w3.end(arr);
        } else {
          w3.writeNull();
        }
      }
      final arg3 = arena.bufferSlice(w3.bytes);

      // Decode back straight from arena slices.
      final r2 = BinReader(arg2.ptr.asTypedList(arg2.len));
      final outS = r2.readNull() ? null : r2.readStr();
      r2.requireDone();

      final r3 = BinReader(arg3.ptr.asTypedList(arg3.len));
      final outNums = r3.readNull()
          ? null
          : r3.readArrayScope<List<int>>((n) {
              final list = <int>[];
              for (var i = 0; i < n; i++) {
                list.add(r3.readI64());
              }
              return list;
            });
      r3.requireDone();

      return (opt0.isSome, opt0.value, opt1.isSome, opt1.value, outS, outNums);
    });
  }

  final some = encodeAndDecodeMultiOption(99, true, 'hi', const <int>[4, 5]);
  c.that(some.$1 && some.$2 == 99, 'multi-option POD u64 some');
  c.that(some.$3 && some.$4, 'multi-option POD bool some');
  c.eq(some.$5, 'hi', 'multi-option String some');
  c.eq(some.$6?.length, 2, 'multi-option List<int> some len');
  c.eq(some.$6?[1], 5, 'multi-option List<int> some elem');

  final none = encodeAndDecodeMultiOption(null, null, null, null);
  c.that(!none.$1 && !none.$3, 'multi-option POD none');
  c.eq(none.$5, null, 'multi-option String none');
  c.eq(none.$6, null, 'multi-option List<int> none');
}
