/// Direct-First Hybrid FFI pure-Dart prelude ([ModStatus], [DirectException], ABI validation,
/// and Phase 5 `#[batchable]` command-buffer runtime support).
library;

import 'dart:typed_data';

import '../generated/nv_abi_const.generated.dart';
import '../codec/key64.dart';
import '../codec/wire.dart';

/// Signed status codes of Direct-First Hybrid FFI (Rust `NvModStatus`, `#[repr(i32)]`).
enum ModStatus {
  ok(0),
  okNone(1),
  errMessage(-1),
  unsupported(-2),
  permissionDenied(-3),
  invalidArg(-4),
  notFound(-5),
  cancelled(-6),
  ioError(-7),
  internalError(-8),
  schemaMismatch(-9),
  nullHandle(-10),
  codec(-11);

  const ModStatus(this.code);
  final int code;

  static ModStatus? tryFromCode(int code) {
    for (final s in values) {
      if (s.code == code) return s;
    }
    return null;
  }

  static ModStatus fromCode(int code) => tryFromCode(code) ?? ModStatus.internalError;

  static ModStatus decodeCode(int code) {
    final status = tryFromCode(code);
    if (status == null) {
      throw WireCodecException('invalid ModStatus discriminant: $code');
    }
    return status;
  }
}

/// Validates a raw C-ABI `uint8_t` boolean byte (`0` or `1`).
bool decodeBoolAbi(int raw) {
  if (raw == 0) return false;
  if (raw == 1) return true;
  throw DirectException(ModStatus.codec.code, 'invalid ABI bool byte: $raw');
}

/// Exception raised by generated Dart Direct-First clients on negative status or protocol errors.
class DirectException implements Exception {
  const DirectException(this.statusCode, this.message);

  final int statusCode;
  final String message;

  @override
  String toString() => 'DirectException($statusCode): $message';
}

/// Allocates wrapping positive 31-bit session handles (`1..0x7FFFFFFF`) skipping occupied slots.
final class NvSessionIdAllocator {
  int _next = 1;

  int allocate(bool Function(int id) isOccupied) {
    var id = _next;
    while (id <= 0 || isOccupied(id)) {
      id = id >= 0x7FFFFFFF ? 1 : id + 1;
    }
    _next = id >= 0x7FFFFFFF ? 1 : id + 1;
    return id;
  }
}

/// Maps opaque view-token objects (by identity) to monotonic positive integer IDs.
final class NvViewIdRegistry {
  final Map<Object, int> _ids = Map<Object, int>.identity();
  int _next = 1;

  int idFor(Object token) => _ids.putIfAbsent(token, () => _next++);
  int takeId(Object token) => _ids.remove(token) ?? 0;
  void clear() => _ids.clear();
}

// ============================================================================
// Direct-First Phase 5 (`#[batchable]`) Command-Buffer Runtime Support
// ============================================================================

int _nextBatchGen = 1;

/// Allocates a process-unique non-zero batch generation token (`0` is skipped on wrap).
int nextBatchGen() {
  final g = _nextBatchGen;
  _nextBatchGen = g >= 0xFFFFFFFF ? 1 : g + 1;
  return g;
}

/// Returns `true` for protocol-level batch failure statuses (`Codec/SchemaMismatch/NullHandle/InternalError`).
bool isBatchProtocolStatus(int statusCode) =>
    statusCode == ModStatus.codec.code ||
    statusCode == ModStatus.schemaMismatch.code ||
    statusCode == ModStatus.nullHandle.code ||
    statusCode == ModStatus.internalError.code;

/// Lossless fail-fast exception raised by generated Dart `#[batchable]` clients and reply readers.
final class BatchException extends DirectException {
  const BatchException(
    super.statusCode,
    this.opIndex,
    super.message, {
    this.wrongBatch = false,
  });

  final int? opIndex;
  final bool wrongBatch;

  @override
  String toString() =>
      'BatchException($statusCode, opIndex=$opIndex, wrongBatch=$wrongBatch): $message';
}

/// Typed handle indexing one non-void reply inside a [BatchReplyTable].
final class BatchReplyToken<T> {
  const BatchReplyToken(this.replyIdx, this.batchGen, this.expectedOpcode, this.decode);

  final int replyIdx;
  final int batchGen;
  final int expectedOpcode;
  final T Function(WireReader reader) decode;
}

int _readLeU32At(Uint8List bytes, int offset) =>
    bytes[offset] +
    (bytes[offset + 1] << 8) +
    (bytes[offset + 2] << 16) +
    bytes[offset + 3] * 0x1000000;

/// Validated trailer-indexed batch reply buffer supporting O(1) typed random-access reads.
final class BatchReplyTable {
  BatchReplyTable._(this._bytes, this._trailerStart, this._replyCount, this._batchGen);

  factory BatchReplyTable.empty(int batchGen) => BatchReplyTable._(Uint8List(0), 0, 0, batchGen);

  factory BatchReplyTable.parse(Uint8List bytes, int batchGen, int expectedReplies) {
    if (bytes.length > nvDirectBatchMaxBytes) {
      throw BatchException(ModStatus.codec.code, null, 'batch reply buffer exceeds max bytes');
    }
    if (bytes.isEmpty) {
      if (expectedReplies == 0) return BatchReplyTable.empty(batchGen);
      throw BatchException(ModStatus.codec.code, null, 'missing batch reply trailer');
    }
    if (expectedReplies <= 0 || bytes.length < 12) {
      throw BatchException(ModStatus.codec.code, null, 'unexpected or truncated batch reply buffer');
    }
    final replyCount = _readLeU32At(bytes, bytes.length - 4);
    if (replyCount == 0 || replyCount > nvDirectBatchMaxOps || replyCount != expectedReplies) {
      throw BatchException(ModStatus.codec.code, null, 'batch reply count mismatch');
    }
    final trailerBytes = (replyCount + 2) * 4;
    if (trailerBytes > bytes.length) {
      throw BatchException(ModStatus.codec.code, null, 'batch reply trailer exceeds buffer');
    }
    final trailerStart = bytes.length - trailerBytes;
    if (_readLeU32At(bytes, trailerStart) != 0) {
      throw BatchException(ModStatus.codec.code, null, 'invalid initial batch reply offset');
    }
    var prev = 0;
    for (var i = 0; i < replyCount; i++) {
      final next = _readLeU32At(bytes, trailerStart + (i + 1) * 4);
      if (next < prev + 2 || next > trailerStart) {
        throw BatchException(ModStatus.codec.code, null, 'non-monotonic batch reply offset');
      }
      prev = next;
    }
    if (prev != trailerStart) {
      throw BatchException(ModStatus.codec.code, null, 'batch reply end offset mismatch');
    }
    return BatchReplyTable._(bytes, trailerStart, replyCount, batchGen);
  }

  final Uint8List _bytes;
  final int _trailerStart;
  final int _replyCount;
  final int _batchGen;

  int get length => _replyCount;
  bool get isEmpty => _replyCount == 0;
  int get batchGen => _batchGen;
  Uint8List get rawBytes => _bytes;

  T read<T>(BatchReplyToken<T> token) {
    if (token.batchGen != _batchGen) {
      throw BatchException(
        ModStatus.codec.code,
        null,
        'batch reply token does not match this batch',
        wrongBatch: true,
      );
    }
    if (token.replyIdx < 0 || token.replyIdx >= _replyCount) {
      throw BatchException(ModStatus.codec.code, null, 'batch reply token out of bounds');
    }
    final start = _readLeU32At(_bytes, _trailerStart + token.replyIdx * 4);
    final end = _readLeU32At(_bytes, _trailerStart + (token.replyIdx + 1) * 4);
    if (end < start || end > _trailerStart) {
      throw BatchException(ModStatus.codec.code, null, 'corrupt batch reply offset slot');
    }
    final reader = WireReader(Uint8List.sublistView(_bytes, start, end));
    final int opcode;
    try {
      opcode = reader.readU16();
    } on Object {
      throw BatchException(ModStatus.codec.code, null, 'truncated batch reply opcode');
    }
    if (opcode != token.expectedOpcode) {
      throw BatchException(ModStatus.codec.code, null, 'batch reply opcode mismatch');
    }
    try {
      final val = token.decode(reader);
      reader.requireEnd();
      return val;
    } on BatchException {
      rethrow;
    } on Object catch (e) {
      throw BatchException(ModStatus.codec.code, null, 'batch reply payload decode failed: $e');
    }
  }

  T get<T>(BatchReplyToken<T> token) => read(token);
}

/// Single-pass trailer-indexed batch reply encoder for Dart hosts.
final class BatchReplyWriter {
  BatchReplyWriter([int initialCapacity = 256]) : _writer = WireWriter(initialCapacity);

  final WireWriter _writer;
  final List<int> _offsets = <int>[];
  bool _finished = false;
  bool _failed = false;

  int get replyCount => _offsets.length;

  void writeReply(int opcode, void Function(WireWriter w) encode) {
    if (_failed || _finished || _offsets.length >= nvDirectBatchMaxOps) {
      _failed = true;
      throw BatchException(ModStatus.codec.code, null, 'batch reply overflow');
    }
    if (_writer.length > nvDirectBatchMaxBytes) {
      _failed = true;
      throw BatchException(ModStatus.codec.code, null, 'batch reply exceeds max bytes');
    }
    _offsets.add(_writer.length);
    _writer.putU16(opcode);
    try {
      encode(_writer);
    } on Object {
      _failed = true;
      rethrow;
    }
    if (_writer.length > nvDirectBatchMaxBytes) {
      _failed = true;
      throw BatchException(ModStatus.codec.code, null, 'batch reply exceeds max bytes');
    }
  }

  Uint8List finish() {
    if (_failed) {
      throw BatchException(ModStatus.codec.code, null, 'batch reply writer poisoned');
    }
    if (!_finished) {
      _finished = true;
      if (_offsets.isNotEmpty) {
        final trailerStart = _writer.length;
        final trailerBytes = (_offsets.length + 2) * 4;
        if (trailerStart > nvDirectBatchMaxBytes ||
            trailerBytes > nvDirectBatchMaxBytes - trailerStart) {
          _failed = true;
          throw BatchException(ModStatus.codec.code, null, 'batch reply trailer exceeds max bytes');
        }
        for (final off in _offsets) {
          _writer.putU32(off);
        }
        _writer.putU32(trailerStart);
        _writer.putU32(_offsets.length);
      }
    }
    return _writer.asView();
  }
}

/// Writes the 16-byte `#[batchable]` command-buffer header using web-safe [Key64] halves.
void writeBatchHeader(WireWriter w, int opCount, Key64 schemaHash) {
  w.putU8(nvDirectBatchVersion);
  w.putU8(0);
  w.putU16(0);
  w.putU32(opCount);
  w.putU32(schemaHash.lo);
  w.putU32(schemaHash.hi);
}

/// Validates and parses the 16-byte `#[batchable]` command-buffer header.
({int opCount, WireReader reader}) readBatchHeader(Uint8List cmds, Key64 expectedSchemaHash) {
  if (cmds.length > nvDirectBatchMaxBytes) {
    throw BatchException(ModStatus.codec.code, null, 'batch exceeds max bytes');
  }
  if (cmds.isEmpty) {
    return (opCount: 0, reader: WireReader(Uint8List(0)));
  }
  if (cmds.length < nvDirectBatchHeaderSize) {
    throw BatchException(ModStatus.codec.code, null, 'truncated batch header');
  }
  final r = WireReader(cmds);
  final version = r.readU8();
  final flags = r.readU8();
  final reserved = r.readU16();
  final opCount = r.readU32();
  final actualHash = Key64(r.readU32(), r.readU32());
  if (version != nvDirectBatchVersion || flags != 0 || reserved != 0) {
    throw BatchException(ModStatus.codec.code, null, 'invalid batch header');
  }
  if (actualHash != expectedSchemaHash) {
    throw BatchException(ModStatus.schemaMismatch.code, null, 'batch schema hash mismatch');
  }
  if (opCount > nvDirectBatchMaxOps || opCount * 2 > r.remaining) {
    throw BatchException(ModStatus.codec.code, null, 'invalid batch op count');
  }
  if (opCount == 0 && r.remaining != 0) {
    throw BatchException(ModStatus.codec.code, null, 'trailing bytes on empty batch');
  }
  return (opCount: opCount, reader: r);
}
