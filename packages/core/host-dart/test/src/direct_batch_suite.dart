import 'dart:convert' show utf8;
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';

import 'check.dart';

void runDirectBatch(Check c) {
  // 1. patchU32 + 16 MiB cap + depth 64
  final w = WireWriter();
  w.putU32(0x11223344);
  w.putU32(0);
  w.patchU32(4, 0xAABBCCDD);
  final r = WireReader(w.toBytes());
  c.eq(r.readU32(), 0x11223344, 'wire patchU32 word0');
  c.eq(r.readU32(), 0xAABBCCDD, 'wire patchU32 word1');
  r.requireEnd();
  c.throwsA<WireCodecException>(() => w.patchU32(-1, 1), 'patchU32 neg');
  c.throwsA<WireCodecException>(() => w.patchU32(5, 1), 'patchU32 oob');

  final over = WireWriter()..putU32(maxWireBytes + 1);
  final overBytes = over.toBytes();
  final e1 = c.throwsA<WireCodecException>(() => WireReader(overBytes).readBytes(), 'readBytes >16MiB');
  if (e1 != null) c.eq(e1.kind, WireCodecErrorKind.lenOverflow, 'readBytes kind');
  final e2 = c.throwsA<WireCodecException>(() => WireReader(overBytes).readStr(), 'readStr >16MiB');
  if (e2 != null) c.eq(e2.kind, WireCodecErrorKind.lenOverflow, 'readStr kind');

  final dr = WireReader(Uint8List(0));
  for (var i = 0; i < maxWireDepth; i++) {
    dr.enterDepth();
  }
  final e3 = c.throwsA<WireCodecException>(dr.enterDepth, 'depth 65 throws');
  if (e3 != null) c.eq(e3.kind, WireCodecErrorKind.depthExceeded, 'depth kind');
  dr.leaveDepth();
  dr.enterDepth();

  // 2. Batch header validation
  const hash = Key64(0x89ABCDEF, 0x01234567);
  final bw = WireWriter();
  writeBatchHeader(bw, 2, hash);
  bw.putU16(1);
  bw.putU16(2);
  final framed = bw.toBytes();
  final hdr = readBatchHeader(framed, hash);
  c.eq(hdr.opCount, 2, 'batch header opCount');
  c.eq(hdr.reader.remaining, 4, 'batch header remaining');
  c.eq(readBatchHeader(Uint8List(0), hash).opCount, 0, 'empty batch header');

  for (var len = 1; len < nvDirectBatchHeaderSize; len++) {
    c.throwsA<BatchException>(() => readBatchHeader(Uint8List.sublistView(framed, 0, len), hash), 'trunc header $len');
  }
  final mm = c.throwsA<BatchException>(
    () => readBatchHeader(framed, const Key64(0x89ABCDEE, 0x01234567)),
    'schema mismatch',
  );
  if (mm != null) {
    c.eq(mm.statusCode, ModStatus.schemaMismatch.code, 'schema mismatch status');
    c.eq(mm.opIndex, null, 'schema mismatch opIndex');
  }

  // 3. BatchReplyWriter (sticky failed latch) + BatchReplyTable + wrongBatch
  final poisoned = BatchReplyWriter();
  c.throwsA<StateError>(() => poisoned.writeReply(1, (_) => throw StateError('boom')), 'writeReply throws');
  c.throwsA<BatchException>(poisoned.finish, 'poisoned writer refuses finish');

  final rw = BatchReplyWriter();
  rw.writeReply(1, (out) => out.putU32(55));
  rw.writeReply(2, (out) => out.putStr('dart'));
  final replies = Uint8List.fromList(rw.finish());
  final g1 = nextBatchGen();
  final g2 = nextBatchGen();
  c.that(g1 != 0 && g1 != g2, 'unique non-zero batchGen');

  final tbl = BatchReplyTable.parse(replies, g1, 2);
  final t0 = BatchReplyToken<int>(0, g1, 1, (rr) => rr.readU32());
  final t1 = BatchReplyToken<String>(1, g1, 2, (rr) => rr.readStr());
  c.eq(tbl.read(t1), 'dart', 'reply 1');
  c.eq(tbl.get(t0), 55, 'reply 0');

  final stale = BatchReplyToken<int>(0, g2, 1, (rr) => rr.readU32());
  final wb = c.throwsA<BatchException>(() => tbl.read(stale), 'wrongBatch');
  if (wb != null) c.that(wb.wrongBatch, 'wrongBatch flag');

  // putUsize rejects negative values and encodes LE u64
  final uw = WireWriter();
  uw.putUsize(0);
  uw.putUsize(42);
  final ur = WireReader(uw.toBytes());
  c.eq(ur.readU64(), 0, 'putUsize 0');
  c.eq(ur.readU64(), 42, 'putUsize 42');
  ur.requireEnd();
  c.throwsA<WireCodecException>(() => uw.putUsize(-1), 'putUsize negative rejected');

  c.that(isBatchProtocolStatus(ModStatus.codec.code), 'protocol status true');
  c.that(!isBatchProtocolStatus(ModStatus.notFound.code), 'protocol status false');

  // NvServiceTransportSchemaExt.verifySchema must dispatch to NvSchemaVerifyingTransport without
  // recursing into the extension method itself.
  final verifying = _RecordingVerifyingTransport();
  final NvServiceTransport asBase = verifying;
  asBase.verifySchema(42, const Key64(1, 2), 'Demo');
  c.eq(verifying.calls, 1, 'verifySchema dispatched once via NvServiceTransport');

  // WireWriter.putBytes / nvWireBytes / nvEncodeOptRawBytes accept Uint8List, List<int>, and String.
  final sw = WireWriter();
  sw.putBytes('');
  sw.putBytes('account:alice');
  sw.putBytes('hello 🌍 café');
  sw.putBytes('a\u0000b');
  sw.putBytes(Uint8List.fromList(const <int>[1, 2, 3]));
  sw.putBytes(<int>[4, 5, 6]);
  final sr = WireReader(sw.toBytes());
  c.eq(sr.readBytes().length, 0, 'putBytes empty string');
  c.eq(utf8.decode(sr.readBytes()), 'account:alice', 'putBytes ascii string');
  c.eq(utf8.decode(sr.readBytes()), 'hello 🌍 café', 'putBytes utf8+emoji string');
  final nulBytes = sr.readBytes();
  c.that(
    nulBytes.length == 3 && nulBytes[0] == 0x61 && nulBytes[1] == 0x00 && nulBytes[2] == 0x62,
    'putBytes embedded NUL',
  );
  final u8Read = sr.readBytes();
  c.that(u8Read.length == 3 && u8Read[0] == 1 && u8Read[2] == 3, 'putBytes Uint8List');
  final listRead = sr.readBytes();
  c.that(listRead.length == 3 && listRead[0] == 4 && listRead[2] == 6, 'putBytes List<int>');
  sr.requireEnd();

  // Every length and width, through both the roomy one-pass path and the measured growth path.
  for (final unit in <String>['a', 'é', '世', '🚀', 'a世🚀é']) {
    for (final n in <int>[1, 7, 16, 33, 64, 200, 5000]) {
      final text = unit * n;
      final reused = WireWriter();
      for (var pass = 0; pass < 2; pass++) {
        reused.clear();
        reused.putU32(0xDECAFBAD);
        reused.putStr(text);
        reused.putU8(7);
        final r = WireReader(reused.toBytes());
        c.eq(r.readU32(), 0xDECAFBAD, 'putStr leaves earlier bytes');
        c.eq(utf8.decode(r.readBytes()), text, 'putStr $unit x $n');
        c.eq(r.readU8(), 7, 'putStr leaves the end in place');
      }
    }
  }

  // Zero-copy identity when passing Uint8List to nvWireBytes
  final raw = Uint8List.fromList(const <int>[9, 8, 7]);
  c.that(identical(nvWireBytes(raw), raw), 'nvWireBytes returns identical Uint8List');
  c.eq(utf8.decode(nvWireBytes('hello 🌍')), 'hello 🌍', 'nvWireBytes String');
  c.eq(nvEncodeOptRawBytes(null)[0], 0, 'nvEncodeOptRawBytes null');
  final optStr = nvEncodeOptRawBytes('hi');
  c.that(optStr.length == 3 && optStr[0] == 1 && optStr[1] == 0x68 && optStr[2] == 0x69, 'nvEncodeOptRawBytes String');

  // A lone surrogate is rejected, never folded into U+FFFD: two keys must not collide.
  c.throwsA<WireCodecException>(() => sw.putBytes('\uD800x'), 'putBytes rejects a lone surrogate');
  c.throwsA<BinCodecException>(() => nvWireBytes('x\uDC00'), 'nvWireBytes rejects a lone surrogate');

  // Invalid runtime types throw ArgumentError
  c.throwsA<ArgumentError>(() => sw.putBytes(42), 'putBytes rejects int');
  c.throwsA<ArgumentError>(() => nvWireBytes(42), 'nvWireBytes rejects int');
  c.throwsA<ArgumentError>(() => nvEncodeOptRawBytes(42), 'nvEncodeOptRawBytes rejects int');
}

final class _RecordingVerifyingTransport implements NvSchemaVerifyingTransport {
  int calls = 0;

  @override
  void verifySchema(int serviceId, Key64 schemaHash, String serviceName) {
    calls += 1;
  }

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) => Uint8List(0);

  @override
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    NvCancelToken? cancelToken,
  }) async =>
      Uint8List(0);

  @override
  Stream<NvRawHostEvent> events(int serviceId) => const Stream<NvRawHostEvent>.empty();
}
