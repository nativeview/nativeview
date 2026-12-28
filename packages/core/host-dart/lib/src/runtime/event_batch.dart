/// Uniform 64-byte `NvEvent` batch encoder/validator/decoder and `NV0V` v2 binary wire codec
/// (web-safe, 53-bit-safe, bit-identical to Rust `nativeview_abi::event`).
library;

import 'dart:typed_data';

import '../codec/bin.dart' show BinCodecException;
import '../generated/nv_abi_const.generated.dart';
import 'hybrid.dart' show DynamicValue;
import '../codec/key64.dart';
import 'event.dart';
import 'paste_codec.dart' show decodePastePayload, validatePasteAndVisibility;
import '../scene/table_reader.dart' show f32FromBits, f32ToBits, nodeIndexMask;
import '../codec/u64_math.dart' show isWeb, two32;
import '../codec/utf8.dart' show decodeUtf8PreserveBom, encodeUtf8Into, isValidUtf8, utf8EncodedLength;

export 'event.dart';

/// Wire magic bytes for a binary `EventBatch` frame (`"NV0V"`, little-endian).
const int nvEventWireMagic = 0x5630564E;

/// Wire format version for 64-byte `NvEvent` batches.
const int nvEventWireVersion = 2;

/// Fixed `NV0V` v2 header size (`magic[4] + version:u16 + count:u32 + bytes_len:u32`).
const int nvEventWireHeaderSize = 14;

const int _internalFramingMask =
    nvEventFlagUtf8Bytes | nvEventFlagInlineKeyUtf8 | nvEventFlagCustomNamed | nvEventFlagKeySplitBytes;

int _canonicalHandle(int raw) => (raw & nodeIndexMask) == 0 ? 0 : (raw & 0xFFFFFFFF);

enum EventBatchErrorKind {
  truncated, trailingBytes, invalidMagic, unsupportedVersion, spanOutOfBounds,
  invalidUtf8, invalidInlineKeyLen, invalidSplitKeyLen, invalidCustomNameLen,
  conflictingFlags, invalidPaste, pastePayloadTooLarge, invalidVisibility,
}

final class EventBatchException implements Exception {
  const EventBatchException(this.kind, this.message);

  final EventBatchErrorKind kind;
  final String message;

  @override
  String toString() => 'EventBatchException(${kind.name}): $message';
}

/// Encoded batch of uniform 64-byte little-endian `NvEvent` records + companion byte arena.
final class EventBatch {
  const EventBatch._(this.eventCount, this.records, this.bytes);

  static final EventBatch empty = EventBatch._(0, Uint8List(0), Uint8List(0));

  final int eventCount;
  final Uint8List records;
  final Uint8List bytes;

  /// Encodes [events] into contiguous 64-byte LE `NvEvent` records + shared byte arena.
  ///
  /// Throws [BinCodecException] on lone UTF-16 surrogates and [ArgumentError] on unsupported
  /// structured values.
  factory EventBatch.encode(List<RuntimeEvent> events, {int defaultSurfaceId = 0}) {
    if (events.isEmpty) {
      return empty;
    }
    final records = Uint8List(events.length * nvEventSize);
    final arena = _HeapArenaSink();
    _encodeIntoSink(events, records, arena, defaultSurfaceId: defaultSurfaceId);
    return EventBatch._(events.length, records, arena.takeBytes());
  }

  /// Encodes [events] directly into caller-provided [records] (length `>= events.length * 64`)
  /// and a direct arena reservation callback [reserveArena] (used by `RuntimeSession` to encode
  /// straight into native FFI blocks with zero intermediate `Uint8List` allocations or copies).
  ///
  /// Returns the total byte length written into the arena.
  static int encodeInto(
    List<RuntimeEvent> events, {
    required Uint8List records,
    required Uint8List Function(int minCapacity, int preserveLen) reserveArena,
    int defaultSurfaceId = 0,
  }) {
    if (events.isEmpty) return 0;
    final arena = _DirectArenaSink(reserveArena);
    _encodeIntoSink(events, records, arena, defaultSurfaceId: defaultSurfaceId);
    return arena.length;
  }

  static void _encodeIntoSink(
    List<RuntimeEvent> events,
    Uint8List records,
    _ArenaSink arena, {
    int defaultSurfaceId = 0,
  }) {
    final view = ByteData.sublistView(records);

    for (var i = 0; i < events.length; i++) {
      final e = events[i];
      final base = i * nvEventSize;
      final ts = e.timestamp;
      final rawSurface = _canonicalHandle(e.surfaceId);
      final surface = rawSurface != 0 ? rawSurface : _canonicalHandle(defaultSurfaceId);
      var flags = e.flags & ~_internalFramingMask;
      var p0 = 0, p1 = 0, p2 = 0, p3 = 0, p4 = 0, p5 = 0;
      var byteOff = 0, byteLen = 0;

      final isGenericTable = e.isRawTable ||
          (e.table != nvTableCustom && e.table != nvTableInteraction && e.table != nvTableScroll && e.table != nvTableLayout);
      if (isGenericTable) {
        final rp = e.rawPayload;
        if (rp != null) {
          if (rp.isNotEmpty) p0 = rp[0] & 0xFFFFFFFF;
          if (rp.length > 1) p1 = rp[1] & 0xFFFFFFFF;
          if (rp.length > 2) p2 = rp[2] & 0xFFFFFFFF;
          if (rp.length > 3) p3 = rp[3] & 0xFFFFFFFF;
          if (rp.length > 4) p4 = rp[4] & 0xFFFFFFFF;
          if (rp.length > 5) p5 = rp[5] & 0xFFFFFFFF;
        }
        if (e.hasUtf8Text) {
          final textLen = utf8EncodedLength(e.text);
          flags |= nvEventFlagUtf8Bytes;
          if (textLen > 0) {
            byteOff = arena.length;
            arena.writeUtf8(e.text, textLen);
            byteLen = textLen;
          }
        } else {
          final rawData = e.data;
          if (rawData != null && rawData.isNotEmpty) {
            byteOff = arena.length;
            arena.writeBytes(rawData);
            byteLen = rawData.length;
          }
        }
      } else if (e.table == nvTableCustom) {
        final nameLen = utf8EncodedLength(e.name);
        final payloadBytes = e.data ?? (e.value != null ? DynamicValue.fromObject(e.value).bytes : null);
        final dataLen = payloadBytes?.length ?? 0;
        flags |= nvEventFlagCustomNamed;
        p0 = nameLen;
        if (nameLen + dataLen > 0) {
          byteOff = arena.length;
          arena.writeUtf8(e.name, nameLen);
          if (payloadBytes != null && dataLen > 0) {
            arena.writeBytes(payloadBytes);
          }
          byteLen = nameLen + dataLen;
        }
      } else if (e.table == nvTableInteraction &&
          (e.event == NvInteractionEvent.keyDown.code || e.event == NvInteractionEvent.keyUp.code)) {
        final keyLen = utf8EncodedLength(e.key);
        final codeLen = utf8EncodedLength(e.code);
        p0 = e.keyCode & 0xFFFFFFFF;
        p1 = keyLen;
        if (keyLen <= nvEventInlineKeyCap) {
          flags |= nvEventFlagInlineKeyUtf8;
          // Zero inline key slot in case `records` is a reused native staging block.
          for (var z = 0; z < nvEventInlineKeyCap; z++) {
            records[base + 40 + z] = 0;
          }
          encodeUtf8Into(e.key, records, base + 40);
          if (codeLen > 0) {
            flags |= nvEventFlagUtf8Bytes;
            byteOff = arena.length;
            arena.writeUtf8(e.code, codeLen);
            byteLen = codeLen;
          }
        } else {
          flags |= nvEventFlagKeySplitBytes | nvEventFlagUtf8Bytes;
          byteOff = arena.length;
          arena
            ..writeUtf8(e.key, keyLen)
            ..writeUtf8(e.code, codeLen);
          byteLen = keyLen + codeLen;
        }
      } else if (e.table == nvTableInteraction) {
        switch (NvInteractionEvent.fromCode(e.event)) {
          case NvInteractionEvent.press:
          case NvInteractionEvent.contextMenu:
          case NvInteractionEvent.wheel:
            p0 = f32ToBits(e.x);
            p1 = f32ToBits(e.y);
          case NvInteractionEvent.pointerDown:
          case NvInteractionEvent.pointerMove:
          case NvInteractionEvent.pointerUp:
          case NvInteractionEvent.pointerEnter:
          case NvInteractionEvent.pointerLeave:
          case NvInteractionEvent.pointerCancel:
          case NvInteractionEvent.gotPointerCapture:
          case NvInteractionEvent.lostPointerCapture:
            p0 = f32ToBits(e.x);
            p1 = f32ToBits(e.y);
            p2 = e.pointerId & 0xFFFFFFFF;
            p3 = (e.pointerButtons & 0xFFFF) |
                ((e.pointerType & 0xFF) << nvPointerTypeShift) |
                (e.isPrimary && !e.isRawPointer ? nvPointerPrimaryBit : 0);
            if (e.isScrub) p4 = e.payload4 & 0xFFFFFFFF;
            flags &= ~nvEventFlagPointerExt;
            if (e.pointerExt case final ext?) {
              flags |= nvEventFlagPointerExt;
              byteOff = arena.length;
              arena.writePointerExt(ext);
              byteLen = nvPointerExtSize;
            }
          case NvInteractionEvent.magnify:
          case NvInteractionEvent.rotate:
            p0 = f32ToBits(e.x);
            p1 = f32ToBits(e.y);
            p2 = f32ToBits(e.delta);
            p3 = e.trackpadPhase?.code ?? 0;
            // Trackpad samples carry no norm or extension record (Rust `validate_gesture_event`).
            flags &= ~(nvEventFlagTargetLocalNorm | nvEventFlagPointerExt);
          case NvInteractionEvent.paste:
            final pt = e.pasteText, ph = e.pasteHtml, pfList = e.pasteFiles;
            final tLen = pt == null ? 0 : utf8EncodedLength(pt);
            final hLen = ph == null ? 0 : utf8EncodedLength(ph);
            var total = nvPasteHeaderBytes + tLen + hLen;
            if (total > nvPasteMaxPayloadBytes) throw ArgumentError('paste payload exceeds $nvPasteMaxPayloadBytes bytes');
            var trunc = e.pasteTruncated;
            var kept = 0;
            if (pfList != null) {
              for (final f in pfList) {
                if (kept >= nvPasteMaxFiles) { trunc = true; break; }
                final need = nvPasteFileHeaderBytes + utf8EncodedLength(f.name) + utf8EncodedLength(f.mime) + f.bytes.length;
                if (need > nvPasteMaxPayloadBytes - total) { trunc = true; break; }
                total += need;
                kept++;
              }
            }
            p0 = (pt != null ? nvPasteFlagHasText : 0) | (ph != null ? nvPasteFlagHasHtml : 0) |
                (kept > 0 ? nvPasteFlagHasFiles : 0) | (trunc ? nvPasteFlagTruncated : 0);
            p1 = kept;
            p2 = tLen;
            p3 = hLen;
            flags &= ~(nvEventFlagTargetLocalNorm | nvEventFlagRawPointer | nvEventFlagPointerExt | nvEventFlagScrub);
            if (tLen > 0 || hLen > 0 || kept > 0) {
              byteOff = arena.length;
              arena..writeU32Le(nvPasteWireMagic)..writeU32Le(tLen)..writeU32Le(hLen)..writeU32Le(kept);
              if (tLen > 0) arena.writeUtf8(pt!, tLen);
              if (hLen > 0) arena.writeUtf8(ph!, hLen);
              for (var fi = 0; fi < kept; fi++) {
                final f = pfList![fi];
                final nl = utf8EncodedLength(f.name), ml = utf8EncodedLength(f.mime);
                arena..writeU32Le(nl)..writeU32Le(ml)..writeU32Le(f.bytes.length);
                if (nl > 0) arena.writeUtf8(f.name, nl);
                if (ml > 0) arena.writeUtf8(f.mime, ml);
                if (f.bytes.isNotEmpty) arena.writeBytes(f.bytes);
              }
              byteLen = total;
            }
          case NvInteractionEvent.focus:
          case NvInteractionEvent.blur:
          case NvInteractionEvent.keyDown:
          case NvInteractionEvent.keyUp:
          case null:
            break;
        }
      } else if (e.table == nvTableScroll || e.table == nvTableLayout) {
        p0 = f32ToBits(e.x);
        p1 = f32ToBits(e.y);
        p2 = f32ToBits(e.width);
        p3 = f32ToBits(e.height);
        p4 = e.payload4 & 0xFFFFFFFF;
      }

      view
        ..setUint32(base + 0, ts.lo, Endian.little)
        ..setUint32(base + 4, ts.hi, Endian.little)
        ..setUint32(base + 8, e.table.lo, Endian.little)
        ..setUint32(base + 12, e.table.hi, Endian.little)
        ..setUint32(base + 16, surface, Endian.little)
        ..setUint32(base + 20, _canonicalHandle(e.nodeId), Endian.little)
        ..setUint32(base + 24, e.event & 0xFFFFFFFF, Endian.little)
        ..setUint32(base + 28, flags & 0xFFFFFFFF, Endian.little)
        ..setUint32(base + 32, p0, Endian.little)
        ..setUint32(base + 36, p1, Endian.little);
      // Preserve inline key bytes already written to `records[base + 40 .. base + 56]`.
      if ((flags & nvEventFlagInlineKeyUtf8) == 0) {
        view
          ..setUint32(base + 40, p2, Endian.little)
          ..setUint32(base + 44, p3, Endian.little)
          ..setUint32(base + 48, p4, Endian.little)
          ..setUint32(base + 52, p5, Endian.little);
      }
      view
        ..setUint32(base + 56, byteOff, Endian.little)
        ..setUint32(base + 60, byteLen, Endian.little);
    }
  }

  /// Encodes this batch as a little-endian `NV0V` v2 wire frame.
  Uint8List toWireBytes() {
    final out = Uint8List(nvEventWireHeaderSize + records.length + bytes.length);
    final h = ByteData.sublistView(out);
    h
      ..setUint32(0, nvEventWireMagic, Endian.little)
      ..setUint16(4, nvEventWireVersion, Endian.little)
      ..setUint32(6, eventCount, Endian.little)
      ..setUint32(10, bytes.length, Endian.little);
    out.setRange(nvEventWireHeaderSize, nvEventWireHeaderSize + records.length, records);
    out.setRange(nvEventWireHeaderSize + records.length, out.length, bytes);
    return out;
  }

  /// Decodes and validates a little-endian `NV0V` v2 wire frame (mirrors Rust `EventBatchBuf::decode_wire`).
  factory EventBatch.fromWireBytes(Uint8List raw) {
    if (raw.length < nvEventWireHeaderSize) {
      throw const EventBatchException(EventBatchErrorKind.truncated, 'NV0V header truncated');
    }
    final h = ByteData.sublistView(raw);
    final magic = h.getUint32(0, Endian.little);
    if (magic != nvEventWireMagic) {
      throw EventBatchException(EventBatchErrorKind.invalidMagic, 'magic 0x${magic.toRadixString(16)}');
    }
    final version = h.getUint16(4, Endian.little);
    if (version != nvEventWireVersion) {
      throw EventBatchException(EventBatchErrorKind.unsupportedVersion, 'NV0V version $version != $nvEventWireVersion');
    }
    final count = h.getUint32(6, Endian.little);
    final bytesLen = h.getUint32(10, Endian.little);
    final bodyRem = raw.length - nvEventWireHeaderSize;
    if (count > bodyRem ~/ nvEventSize) {
      throw EventBatchException(EventBatchErrorKind.truncated, 'NV0V truncated: $count events');
    }
    final evBytes = count * nvEventSize;
    if (bytesLen > bodyRem - evBytes) {
      throw EventBatchException(EventBatchErrorKind.truncated, 'NV0V truncated: $bytesLen arena bytes');
    }
    final expectedTotal = nvEventWireHeaderSize + evBytes + bytesLen;
    if (raw.length > expectedTotal) {
      throw EventBatchException(EventBatchErrorKind.trailingBytes, '${raw.length - expectedTotal} trailing bytes');
    }
    final recView = Uint8List.sublistView(raw, nvEventWireHeaderSize, nvEventWireHeaderSize + evBytes);
    final arenaView = Uint8List.sublistView(raw, nvEventWireHeaderSize + evBytes, expectedTotal);
    validateRaw(recView, arenaView);
    return EventBatch._(count, recView, arenaView);
  }

  /// Validates every 64-byte record in [records] against [arena] (mirrors Rust `validate_one_event`).
  static void validateRaw(Uint8List records, Uint8List arena) {
    if (records.length % nvEventSize != 0) {
      throw EventBatchException(
          EventBatchErrorKind.truncated, 'records length ${records.length} not multiple of $nvEventSize');
    }
    final count = records.length ~/ nvEventSize;
    final view = ByteData.sublistView(records);
    for (var i = 0; i < count; i++) {
      final base = i * nvEventSize;
      final flags = view.getUint32(base + 28, Endian.little);
      final p0 = view.getUint32(base + 32, Endian.little);
      final p1 = view.getUint32(base + 36, Endian.little);
      final off = view.getUint32(base + 56, Endian.little);
      final len = view.getUint32(base + 60, Endian.little);
      if (off > arena.length || len > arena.length - off) {
        throw EventBatchException(
            EventBatchErrorKind.spanOutOfBounds, 'event $i span [$off, +$len) outside arena (${arena.length})');
      }
      final hasUtf8 = (flags & nvEventFlagUtf8Bytes) != 0;
      final hasInlineKey = (flags & nvEventFlagInlineKeyUtf8) != 0;
      final hasSplitKey = (flags & nvEventFlagKeySplitBytes) != 0;
      final hasCustom = (flags & nvEventFlagCustomNamed) != 0;
      if ((hasInlineKey && hasSplitKey) || (hasCustom && (hasInlineKey || hasSplitKey))) {
        throw EventBatchException(
            EventBatchErrorKind.conflictingFlags, 'event $i conflicting framing flags 0x${flags.toRadixString(16)}');
      }
      if (hasUtf8 && !isValidUtf8(arena, off, off + len)) {
        throw EventBatchException(EventBatchErrorKind.invalidUtf8, 'event $i invalid UTF-8 bytes');
      }
      if (hasInlineKey) {
        if (p1 > nvEventInlineKeyCap) {
          throw EventBatchException(
              EventBatchErrorKind.invalidInlineKeyLen, 'event $i inline key len $p1 > $nvEventInlineKeyCap');
        }
        if (!isValidUtf8(records, base + 40, base + 40 + p1)) {
          throw EventBatchException(EventBatchErrorKind.invalidUtf8, 'event $i invalid inline key UTF-8');
        }
      }
      if (hasSplitKey) {
        if (p1 > len) {
          throw EventBatchException(EventBatchErrorKind.invalidSplitKeyLen, 'event $i split key len $p1 > $len');
        }
        if (!isValidUtf8(arena, off, off + p1) || !isValidUtf8(arena, off + p1, off + len)) {
          throw EventBatchException(EventBatchErrorKind.invalidUtf8, 'event $i invalid split key/code UTF-8');
        }
      }
      if (hasCustom) {
        if (p0 > len) {
          throw EventBatchException(EventBatchErrorKind.invalidCustomNameLen, 'event $i custom name len $p0 > $len');
        }
        if (!isValidUtf8(arena, off, off + p0)) {
          throw EventBatchException(EventBatchErrorKind.invalidUtf8, 'event $i invalid custom name UTF-8');
        }
      }
      validatePasteAndVisibility(i, view, base, flags, arena, off, len);
    }
  }

  /// Validates and decodes raw `(records, arena)` into [RuntimeEvent]s (shared by wire + FFI).
  ///
  /// Uses zero-copy [Uint8List.sublistView] slices for [arena] payloads by default; pass
  /// `copySlices: true` when [arena] borrows ephemeral native FFI memory.
  static List<RuntimeEvent> validateAndDecode(
    Uint8List records,
    Uint8List arena, {
    bool copySlices = false,
  }) {
    validateRaw(records, arena);
    final count = records.length ~/ nvEventSize;
    if (count == 0) {
      return const <RuntimeEvent>[];
    }
    final view = ByteData.sublistView(records);
    final out = <RuntimeEvent>[];
    for (var i = 0; i < count; i++) {
      final base = i * nvEventSize;
      final ts = Key64(view.getUint32(base + 0, Endian.little), view.getUint32(base + 4, Endian.little));
      final table = Key64(view.getUint32(base + 8, Endian.little), view.getUint32(base + 12, Endian.little));
      final surface = _canonicalHandle(view.getUint32(base + 16, Endian.little));
      final node = _canonicalHandle(view.getUint32(base + 20, Endian.little));
      final event = view.getUint32(base + 24, Endian.little);
      final flags = view.getUint32(base + 28, Endian.little);
      final p0 = view.getUint32(base + 32, Endian.little);
      final p1 = view.getUint32(base + 36, Endian.little);
      final p2 = view.getUint32(base + 40, Endian.little);
      final p3 = view.getUint32(base + 44, Endian.little);
      final p4 = view.getUint32(base + 48, Endian.little);
      final p5 = view.getUint32(base + 52, Endian.little);
      final off = view.getUint32(base + 56, Endian.little);
      final len = view.getUint32(base + 60, Endian.little);
      final tsUs = ts.hi < (isWeb ? 0x200000 : 0x80000000) ? ts.hi * two32 + ts.lo : 0;

      String utf8Slice(Uint8List src, int start, int n) =>
          n == 0 ? '' : decodeUtf8PreserveBom(Uint8List.sublistView(src, start, start + n));

      final hasUtf8 = (flags & nvEventFlagUtf8Bytes) != 0;
      final hasInlineKey = (flags & nvEventFlagInlineKeyUtf8) != 0;
      final hasSplitKey = (flags & nvEventFlagKeySplitBytes) != 0;
      final hasCustom = (flags & nvEventFlagCustomNamed) != 0;

      var x = 0.0, y = 0.0, width = 0.0, height = 0.0, delta = 0.0;
      NvTrackpadPhase? trackpadPhase;
      var pointerId = 0, pointerButtons = 0, pointerType = 0, keyCode = 0;
      var isPrimary = false;
      PointerExt? pointerExt;
      var key = '', code = '', text = '', name = '';
      Uint8List? data;
      Object? value;

      if (hasCustom) {
        name = utf8Slice(arena, off, p0);
        final slice = Uint8List.sublistView(arena, off + p0, off + len);
        final rawData = copySlices ? Uint8List.fromList(slice) : slice;
        data = rawData;
        if (rawData.isNotEmpty) {
          try {
            value = DynamicValue(rawData).toObject();
          } on BinCodecException {
            // Malformed `NvBinValue` payload stays raw in `data` without dropping the batch.
            value = null;
          }
        }
      } else if (hasInlineKey) {
        keyCode = p0;
        key = utf8Slice(records, base + 40, p1);
        code = hasUtf8 ? utf8Slice(arena, off, len) : '';
      } else if (hasSplitKey) {
        keyCode = p0;
        key = utf8Slice(arena, off, p1);
        code = utf8Slice(arena, off + p1, len - p1);
      } else if (hasUtf8) {
        text = utf8Slice(arena, off, len);
      } else if (len > 0) {
        final slice = Uint8List.sublistView(arena, off, off + len);
        data = copySlices ? Uint8List.fromList(slice) : slice;
      }

      String? pasteText, pasteHtml;
      List<PasteFile>? pasteFiles;
      var pasteTruncated = false;
      if (table == nvTableInteraction) {
        switch (NvInteractionEvent.fromCode(event)) {
          case NvInteractionEvent.press:
          case NvInteractionEvent.contextMenu:
          case NvInteractionEvent.wheel:
            x = f32FromBits(p0);
            y = f32FromBits(p1);
          case NvInteractionEvent.pointerDown:
          case NvInteractionEvent.pointerMove:
          case NvInteractionEvent.pointerUp:
          case NvInteractionEvent.pointerEnter:
          case NvInteractionEvent.pointerLeave:
          case NvInteractionEvent.pointerCancel:
          case NvInteractionEvent.gotPointerCapture:
          case NvInteractionEvent.lostPointerCapture:
            x = f32FromBits(p0);
            y = f32FromBits(p1);
            pointerId = p2;
            pointerButtons = p3 & nvPointerButtonsMask;
            pointerType = (p3 >>> nvPointerTypeShift) & 0xFF;
            isPrimary = (p3 & nvPointerPrimaryBit) != 0;
            if ((flags & nvEventFlagPointerExt) != 0 && data != null) {
              pointerExt = PointerExt.fromBytes(data);
            }
          case NvInteractionEvent.magnify:
          case NvInteractionEvent.rotate:
            x = f32FromBits(p0);
            y = f32FromBits(p1);
            delta = f32FromBits(p2);
            trackpadPhase = NvTrackpadPhase.fromCode(p3);
          case NvInteractionEvent.focus:
          case NvInteractionEvent.blur:
          case NvInteractionEvent.keyDown:
          case NvInteractionEvent.keyUp:
            break;
          case NvInteractionEvent.paste:
            final p = decodePastePayload(p0, p1, p2, p3, data);
            pasteText = p.text; pasteHtml = p.html; pasteFiles = p.files; pasteTruncated = p.truncated;
          case null:
            break;
        }
      } else if (table == nvTableScroll || table == nvTableLayout) {
        x = f32FromBits(p0);
        y = f32FromBits(p1);
        width = f32FromBits(p2);
        height = f32FromBits(p3);
      }

      out.add(RuntimeEvent(
        table: table,
        event: event,
        surfaceId: surface,
        nodeId: node,
        timestampUs: tsUs,
        timestamp: ts,
        flags: flags,
        x: x,
        y: y,
        width: width,
        height: height,
        pointerId: pointerId,
        pointerButtons: pointerButtons,
        pointerType: pointerType,
        isPrimary: isPrimary,
        pointerExt: pointerExt,
        delta: delta,
        trackpadPhase: trackpadPhase,
        keyCode: keyCode,
        key: key,
        code: code,
        text: text,
        name: name,
        data: data,
        value: value,
        pasteText: pasteText,
        pasteHtml: pasteHtml,
        pasteFiles: pasteFiles,
        pasteTruncated: pasteTruncated,
        p0: p0,
        p1: p1,
        p2: p2,
        p3: p3,
        p4: p4,
        p5: p5,
        hasFlatPayload: true,
        hasUtf8Text: hasUtf8 && !hasCustom && !hasInlineKey && !hasSplitKey,
      ));
    }
    return out;
  }

  /// Decodes this batch into owned [RuntimeEvent]s.
  List<RuntimeEvent> decodeEvents() => validateAndDecode(records, bytes);
}

abstract final class _ArenaSink {
  int _len = 0;

  int get length => _len;

  Uint8List _ensureWritable(int extra);

  void writeUtf8(String s, int byteLen) {
    if (byteLen == 0) return;
    final dst = _ensureWritable(byteLen);
    _len = encodeUtf8Into(s, dst, _len);
  }

  void writeBytes(Uint8List src) {
    if (src.isEmpty) return;
    final dst = _ensureWritable(src.length);
    dst.setRange(_len, _len + src.length, src);
    _len += src.length;
  }

  void writeU32Le(int value) {
    final dst = _ensureWritable(4);
    ByteData.sublistView(dst, _len, _len + 4).setUint32(0, value & 0xFFFFFFFF, Endian.little);
    _len += 4;
  }

  void writePointerExt(PointerExt ext) {
    final dst = _ensureWritable(nvPointerExtSize);
    ext.writeInto(dst, _len);
    _len += nvPointerExtSize;
  }
}

final class _HeapArenaSink extends _ArenaSink {
  Uint8List _buf = Uint8List(0);

  @override
  Uint8List _ensureWritable(int extra) {
    final need = _len + extra;
    if (need <= _buf.length) return _buf;
    var cap = _buf.isEmpty ? 64 : _buf.length * 2;
    while (cap < need) {
      cap *= 2;
    }
    final next = Uint8List(cap)..setRange(0, _len, _buf);
    _buf = next;
    return _buf;
  }

  Uint8List takeBytes() => _len == 0 ? Uint8List(0) : Uint8List.sublistView(_buf, 0, _len);
}

final class _DirectArenaSink extends _ArenaSink {
  _DirectArenaSink(this._reserve);

  final Uint8List Function(int minCapacity, int preserveLen) _reserve;
  Uint8List _buf = Uint8List(0);

  @override
  Uint8List _ensureWritable(int extra) {
    final need = _len + extra;
    if (need <= _buf.length) return _buf;
    // `_reserve` preserves `[0.._len)` before freeing any previous backing block.
    _buf = _reserve(need, _len);
    return _buf;
  }
}
