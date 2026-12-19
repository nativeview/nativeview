// VM-only FFI edge-case and negative-path tests for `HybridArena` and `NvValueTree.toDynamicValue`.
import 'dart:ffi' as ffi;

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_host/ffi.dart';

import 'check.dart';

void runHybridFfiEdgeCases(Check c) {
  _testArenaBoundsAndZeroAllocEmptySlices(c);
  _testArenaUnwindMidTree(c);
  _testToDynamicValueErrorPathsAndSpecialNumbers(c);
}

void _testArenaBoundsAndZeroAllocEmptySlices(Check c) {
  // Invalid initialChunkBytes rejected up front.
  c.throwsA<RangeError>(() => HybridArena(initialChunkBytes: -1), 'negative initialChunkBytes');
  c.throwsA<RangeError>(() => HybridArena(initialChunkBytes: 0x40000000), 'oversized initialChunkBytes');

  // Empty strSlice / bufferSlice allocate zero native slabs.
  HybridArena.using<void>((arena) {
    final s = arena.strSlice('');
    final b = arena.bufferSlice(const <int>[]);
    c.eq(s.ptr, ffi.nullptr, 'empty strSlice ptr');
    c.eq(s.len, 0, 'empty strSlice len');
    c.eq(b.ptr, ffi.nullptr, 'empty bufferSlice ptr');
    c.eq(b.len, 0, 'empty bufferSlice len');
    c.eq(arena.allocatedChunkCount, 0, 'empty slices allocate 0 native slabs');

    // Runtime alignment & negative byteCount checks (must throw RangeError even without asserts).
    for (final badAlign in const <int>[0, -1, 3, 5, 16]) {
      c.throwsA<RangeError>(() => arena.allocBytes(8, align: badAlign), 'allocBytes invalid align $badAlign');
    }
    c.throwsA<RangeError>(() => arena.allocBytes(-1), 'allocBytes negative byteCount');
    c.throwsA<RangeError>(() => arena.allocStructArray<NvValue>(ffi.sizeOf<NvValue>(), -1), 'negative array count');

    for (final goodAlign in const <int>[1, 2, 4, 8]) {
      final p = arena.allocBytes(5, align: goodAlign);
      c.eq(p.address % goodAlign, 0, 'allocBytes align=$goodAlign honored');
    }
  });

  // Async callback returning Future is rejected at runtime (not just debug asserts).
  c.throwsA<StateError>(
    () => HybridArena.using<Future<int>>((_) async => 1),
    'HybridArena.using rejects async Future callback at runtime',
  );
}

void _testArenaUnwindMidTree(Check c) {
  // Mid-tree lone surrogate throw disposes all chunks allocated so far.
  late HybridArena arena1;
  final err1 = c.throwsA<BinCodecException>(
    () => HybridArena.using<void>((arena) {
      arena1 = arena;
      NvValueTree.fromObject(arena, <String, Object?>{
        'ok': 'allocated-before-throw',
        'bad': '\uD800',
      });
    }),
    'mid-tree lone surrogate throws',
  );
  c.eq(err1?.kind, BinErrorKind.invalidUtf8, 'mid-tree lone surrogate error kind');
  c.that(arena1.isDisposed && arena1.allocatedChunkCount == 0, 'arena disposed after mid-tree UTF-8 error');

  // Mid-tree maxDepth throw disposes all chunks allocated so far.
  Object? deep(int n) {
    Object? cur = 'leaf';
    for (var i = 0; i < n; i++) {
      cur = <Object?>[cur];
    }
    return cur;
  }

  late HybridArena arena2;
  final err2 = c.throwsA<BinCodecException>(
    () => HybridArena.using<void>((arena) {
      arena2 = arena;
      NvValueTree.fromObject(arena, deep(binValueMaxDepth + 1));
    }),
    'mid-tree maxDepth throws',
  );
  c.eq(err2?.kind, BinErrorKind.maxDepth, 'mid-tree maxDepth error kind');
  c.that(arena2.isDisposed && arena2.allocatedChunkCount == 0, 'arena disposed after mid-tree maxDepth error');
}

void _testToDynamicValueErrorPathsAndSpecialNumbers(Check c) {
  // Special floats (`NaN`, `+-infinity`) and `u64 > i64::MAX` bit-pattern round-trip through NvValueTree.
  final u64MaxAsI64 = const Key64(0xFFFFFFFF, 0xFFFFFFFF).toSignedInt();
  final u64HighBitAsI64 = const Key64(0x00000001, 0x80000000).toSignedInt();
  HybridArena.using<void>((arena) {
    final special = DynamicValue.fromObject(<String, Object?>{
      'nan': double.nan,
      'inf': double.infinity,
      'ninf': double.negativeInfinity,
      'u64Max': u64MaxAsI64,
      'u64High': u64HighBitAsI64,
    });
    final tree = NvValueTree.fromDynamic(arena, special);
    final rt = NvValueTree.toDynamicValue(tree.root);
    final map = rt.toObject() as Map<String, Object?>;
    c.that((map['nan'] as double).isNaN, 'NvValueTree preserves NaN');
    c.eq(map['inf'], double.infinity, 'NvValueTree preserves +inf');
    c.eq(map['ninf'], double.negativeInfinity, 'NvValueTree preserves -inf');
    c.eq(map['u64Max'], u64MaxAsI64, 'NvValueTree preserves u64::MAX bits');
    c.eq(map['u64High'], u64HighBitAsI64, 'NvValueTree preserves 2^63 + 1 bits');

    // Invalid tag.
    final badTag = ffi.Struct.create<NvValue>()..tag = 99;
    c.eq(
      c.throwsA<BinCodecException>(() => NvValueTree.toDynamicValue(badTag), 'invalid tag')?.kind,
      BinErrorKind.invalidTag,
      'invalidTag error kind',
    );

    // Invalid boolVal > 1.
    final badBool = ffi.Struct.create<NvValue>()
      ..tag = NvValueTag.boolValue.code
      ..data.boolVal = 2;
    c.eq(
      c.throwsA<BinCodecException>(() => NvValueTree.toDynamicValue(badBool), 'boolVal=2')?.kind,
      BinErrorKind.invalidBool,
      'invalidBool error kind',
    );

    // Negative & >u32::MAX len on str / bytes / array / map.
    final dummy = arena.allocBytes(8);
    for (final badLen in const <int>[-1, 0x100000000]) {
      final badStr = ffi.Struct.create<NvValue>()
        ..tag = NvValueTag.str.code
        ..data.strVal.ptr = dummy
        ..data.strVal.len = badLen;
      c.eq(
        c.throwsA<BinCodecException>(() => NvValueTree.toDynamicValue(badStr), 'str len=$badLen')?.kind,
        BinErrorKind.tooLarge,
        'str badLen=$badLen tooLarge',
      );
      final badBytes = ffi.Struct.create<NvValue>()
        ..tag = NvValueTag.bytes.code
        ..data.bytesVal.ptr = dummy
        ..data.bytesVal.len = badLen;
      c.eq(
        c.throwsA<BinCodecException>(() => NvValueTree.toDynamicValue(badBytes), 'bytes len=$badLen')?.kind,
        BinErrorKind.tooLarge,
        'bytes badLen=$badLen tooLarge',
      );
      final badArr = ffi.Struct.create<NvValue>()
        ..tag = NvValueTag.array.code
        ..data.arrayVal.ptr = dummy.cast<NvValue>()
        ..data.arrayVal.len = badLen;
      c.eq(
        c.throwsA<BinCodecException>(() => NvValueTree.toDynamicValue(badArr), 'array len=$badLen')?.kind,
        BinErrorKind.tooLarge,
        'array badLen=$badLen tooLarge',
      );
      final badMap = ffi.Struct.create<NvValue>()
        ..tag = NvValueTag.map.code
        ..data.mapVal.ptr = dummy.cast<NvMapEntry>()
        ..data.mapVal.len = badLen;
      c.eq(
        c.throwsA<BinCodecException>(() => NvValueTree.toDynamicValue(badMap), 'map len=$badLen')?.kind,
        BinErrorKind.tooLarge,
        'map badLen=$badLen tooLarge',
      );
    }

    // (nullptr, len > 0) on str / bytes / array / map.
    for (final tag in const <NvValueTag>[NvValueTag.str, NvValueTag.bytes, NvValueTag.array, NvValueTag.map]) {
      final v = ffi.Struct.create<NvValue>()..tag = tag.code;
      switch (tag) {
        case NvValueTag.str:
          v.data.strVal.len = 2;
        case NvValueTag.bytes:
          v.data.bytesVal.len = 2;
        case NvValueTag.array:
          v.data.arrayVal.len = 1;
        case NvValueTag.map:
          v.data.mapVal.len = 1;
        default:
          break;
      }
      c.eq(
        c.throwsA<BinCodecException>(() => NvValueTree.toDynamicValue(v), 'null ${tag.name} len>0')?.kind,
        BinErrorKind.truncated,
        'null ${tag.name} truncated',
      );
    }

    // Unaligned non-empty array / map pointers rejected with BinCodecException(invalidAlignment).
    final unalignedAddr = arena.allocBytes(64, align: 8).address + 1;
    final unalignedArr = ffi.Struct.create<NvValue>()
      ..tag = NvValueTag.array.code
      ..data.arrayVal.ptr = ffi.Pointer<NvValue>.fromAddress(unalignedAddr)
      ..data.arrayVal.len = 1;
    c.eq(
      c.throwsA<BinCodecException>(() => NvValueTree.toDynamicValue(unalignedArr), 'unaligned array pointer')?.kind,
      BinErrorKind.invalidAlignment,
      'unaligned array error kind',
    );

    final unalignedMap = ffi.Struct.create<NvValue>()
      ..tag = NvValueTag.map.code
      ..data.mapVal.ptr = ffi.Pointer<NvMapEntry>.fromAddress(unalignedAddr)
      ..data.mapVal.len = 1;
    c.eq(
      c.throwsA<BinCodecException>(() => NvValueTree.toDynamicValue(unalignedMap), 'unaligned map pointer')?.kind,
      BinErrorKind.invalidAlignment,
      'unaligned map error kind',
    );

    // Invalid UTF-8 in NvStrSlice and NvMapEntry key.
    final invalidUtf8 = arena.allocBytes(2, align: 1);
    invalidUtf8.asTypedList(2).setAll(0, const <int>[0xC0, 0xAF]);
    final badUtf8Str = ffi.Struct.create<NvValue>()
      ..tag = NvValueTag.str.code
      ..data.strVal.ptr = invalidUtf8
      ..data.strVal.len = 2;
    c.eq(
      c.throwsA<BinCodecException>(() => NvValueTree.toDynamicValue(badUtf8Str), 'invalid UTF-8 str')?.kind,
      BinErrorKind.invalidUtf8,
      'invalid UTF-8 str kind',
    );
    final badEntry = arena.allocStruct<NvMapEntry>(ffi.sizeOf<NvMapEntry>());
    badEntry.ref.key
      ..ptr = invalidUtf8
      ..len = 2;
    final badUtf8Map = ffi.Struct.create<NvValue>()
      ..tag = NvValueTag.map.code
      ..data.mapVal.ptr = badEntry
      ..data.mapVal.len = 1;
    c.eq(
      c.throwsA<BinCodecException>(() => NvValueTree.toDynamicValue(badUtf8Map), 'invalid UTF-8 map key')?.kind,
      BinErrorKind.invalidUtf8,
      'invalid UTF-8 map key kind',
    );
    // App-emitted values decode lossily: the bad string / key becomes U+FFFD, nothing throws.
    c.eq(NvValueTree.toDynamicValue(badUtf8Str, lossyUtf8: true).toObject(), '\uFFFD\uFFFD', 'lossy str');
    c.eq(
      (NvValueTree.toDynamicValue(badUtf8Map, lossyUtf8: true).toObject()! as Map<String, Object?>).keys.single,
      '\uFFFD\uFFFD',
      'lossy map key',
    );
  });
}
