/// Ingress validation and payload decoding for `NvInteractionEvent.paste` and
/// `NvLayoutEvent.visibility` (byte-identical to Rust `packages/core/abi/src/event/{paste,visibility}.rs`).
library;

import 'dart:typed_data';

import '../codec/key64.dart';
import '../codec/utf8.dart' show decodeUtf8PreserveBom, isValidUtf8;
import '../generated/nv_abi_const.generated.dart';
import '../scene/table_reader.dart' show f32FromBits;
import 'event.dart';
import 'event_batch.dart' show EventBatchErrorKind, EventBatchException;

const int _pasteForbiddenFlags = nvEventFlagUtf8Bytes |
    nvEventFlagInlineKeyUtf8 |
    nvEventFlagKeySplitBytes |
    nvEventFlagCustomNamed |
    nvEventFlagTargetLocalNorm |
    nvEventFlagRawPointer |
    nvEventFlagPointerExt |
    nvEventFlagScrub;

const int _pasteKnownFlags =
    nvPasteFlagHasText | nvPasteFlagHasHtml | nvPasteFlagHasFiles | nvPasteFlagTruncated;

const int _visKnownFlags = nvVisibilityFlagVisible | nvVisibilityFlagInitial;

int _u32(Uint8List b, int o) =>
    b[o] | (b[o + 1] << 8) | (b[o + 2] << 16) | (b[o + 3] << 24);

/// Validates `Paste` and `Visibility` records during [EventBatch.validateRaw].
void validatePasteAndVisibility(
  int index,
  ByteData view,
  int base,
  int flags,
  Uint8List arena,
  int off,
  int len,
) {
  final table = Key64(view.getUint32(base + 8, Endian.little), view.getUint32(base + 12, Endian.little));
  final event = view.getUint32(base + 24, Endian.little);
  final p0 = view.getUint32(base + 32, Endian.little);
  final p1 = view.getUint32(base + 36, Endian.little);
  final p2 = view.getUint32(base + 40, Endian.little);
  final p3 = view.getUint32(base + 44, Endian.little);
  final p4 = view.getUint32(base + 48, Endian.little);
  final p5 = view.getUint32(base + 52, Endian.little);

  if (table == nvTableLayout && event == NvLayoutEvent.visibility.code) {
    final ratio = f32FromBits(p1);
    final vw = f32FromBits(p2);
    final vh = f32FromBits(p3);
    if (len != 0 ||
        (flags & _pasteForbiddenFlags) != 0 ||
        (p0 & ~_visKnownFlags) != 0 ||
        !ratio.isFinite ||
        ratio < 0.0 ||
        ratio > 1.0 ||
        !vw.isFinite ||
        vw < 0.0 ||
        !vh.isFinite ||
        vh < 0.0 ||
        p4 != 0 ||
        p5 != 0) {
      throw EventBatchException(EventBatchErrorKind.invalidVisibility, 'event $index malformed visibility');
    }
    return;
  }

  if (table != nvTableInteraction || event != NvInteractionEvent.paste.code) return;

  if ((flags & _pasteForbiddenFlags) != 0) {
    throw EventBatchException(EventBatchErrorKind.conflictingFlags, 'event $index forbidden paste flags');
  }
  if ((p0 & ~_pasteKnownFlags) != 0 ||
      p4 != 0 ||
      p5 != 0 ||
      p1 > nvPasteMaxFiles ||
      (p2 > 0 && (p0 & nvPasteFlagHasText) == 0) ||
      (p3 > 0 && (p0 & nvPasteFlagHasHtml) == 0) ||
      ((p1 > 0) != ((p0 & nvPasteFlagHasFiles) != 0))) {
    throw EventBatchException(EventBatchErrorKind.invalidPaste, 'event $index invalid paste metadata');
  }
  if (len > nvPasteMaxPayloadBytes) {
    throw EventBatchException(
        EventBatchErrorKind.pastePayloadTooLarge, 'event $index paste payload $len > $nvPasteMaxPayloadBytes');
  }
  if (p1 == 0 && p2 == 0 && p3 == 0) {
    if (len != 0) {
      throw EventBatchException(EventBatchErrorKind.invalidPaste, 'event $index non-empty zero-payload paste');
    }
    return;
  }
  if (len < nvPasteHeaderBytes ||
      _u32(arena, off) != nvPasteWireMagic ||
      _u32(arena, off + 4) != p2 ||
      _u32(arena, off + 8) != p3 ||
      _u32(arena, off + 12) != p1) {
    throw EventBatchException(EventBatchErrorKind.invalidPaste, 'event $index invalid paste header');
  }
  var cursor = off + nvPasteHeaderBytes;
  final end = off + len;
  if (p2 > end - cursor) {
    throw EventBatchException(EventBatchErrorKind.invalidPaste, 'event $index paste text out of bounds');
  }
  if (p2 > 0 && !isValidUtf8(arena, cursor, cursor + p2)) {
    throw EventBatchException(EventBatchErrorKind.invalidUtf8, 'event $index invalid paste text UTF-8');
  }
  cursor += p2;
  if (p3 > end - cursor) {
    throw EventBatchException(EventBatchErrorKind.invalidPaste, 'event $index paste html out of bounds');
  }
  if (p3 > 0 && !isValidUtf8(arena, cursor, cursor + p3)) {
    throw EventBatchException(EventBatchErrorKind.invalidUtf8, 'event $index invalid paste html UTF-8');
  }
  cursor += p3;
  for (var f = 0; f < p1; f++) {
    if (nvPasteFileHeaderBytes > end - cursor) {
      throw EventBatchException(EventBatchErrorKind.invalidPaste, 'event $index truncated paste file header');
    }
    final nLen = _u32(arena, cursor);
    final mLen = _u32(arena, cursor + 4);
    final dLen = _u32(arena, cursor + 8);
    cursor += nvPasteFileHeaderBytes;
    if (nLen > end - cursor) {
      throw EventBatchException(EventBatchErrorKind.invalidPaste, 'event $index paste file name out of bounds');
    }
    if (nLen > 0 && !isValidUtf8(arena, cursor, cursor + nLen)) {
      throw EventBatchException(EventBatchErrorKind.invalidUtf8, 'event $index invalid paste file name UTF-8');
    }
    cursor += nLen;
    if (mLen > end - cursor) {
      throw EventBatchException(EventBatchErrorKind.invalidPaste, 'event $index paste file mime out of bounds');
    }
    if (mLen > 0 && !isValidUtf8(arena, cursor, cursor + mLen)) {
      throw EventBatchException(EventBatchErrorKind.invalidUtf8, 'event $index invalid paste file mime UTF-8');
    }
    cursor += mLen;
    if (dLen > end - cursor) {
      throw EventBatchException(EventBatchErrorKind.invalidPaste, 'event $index paste file bytes out of bounds');
    }
    cursor += dLen;
  }
  if (cursor != end) {
    throw EventBatchException(EventBatchErrorKind.invalidPaste, 'event $index trailing paste bytes');
  }
}

/// Decodes a validated `NvInteractionEvent.paste` payload into structured fields.
({String? text, String? html, List<PasteFile>? files, bool truncated}) decodePastePayload(
  int p0,
  int p1,
  int p2,
  int p3,
  Uint8List? data,
) {
  final hasText = (p0 & nvPasteFlagHasText) != 0;
  final hasHtml = (p0 & nvPasteFlagHasHtml) != 0;
  final truncated = (p0 & nvPasteFlagTruncated) != 0;
  if (data == null || data.isEmpty) {
    return (text: hasText ? '' : null, html: hasHtml ? '' : null, files: null, truncated: truncated);
  }
  var cursor = nvPasteHeaderBytes;
  final String? text = p2 > 0
      ? decodeUtf8PreserveBom(Uint8List.sublistView(data, cursor, cursor + p2))
      : (hasText ? '' : null);
  cursor += p2;
  final String? html = p3 > 0
      ? decodeUtf8PreserveBom(Uint8List.sublistView(data, cursor, cursor + p3))
      : (hasHtml ? '' : null);
  cursor += p3;
  List<PasteFile>? files;
  if (p1 > 0) {
    files = <PasteFile>[];
    for (var i = 0; i < p1; i++) {
      final nLen = _u32(data, cursor);
      final mLen = _u32(data, cursor + 4);
      final dLen = _u32(data, cursor + 8);
      cursor += nvPasteFileHeaderBytes;
      final name = nLen > 0 ? decodeUtf8PreserveBom(Uint8List.sublistView(data, cursor, cursor + nLen)) : '';
      cursor += nLen;
      final mime = mLen > 0 ? decodeUtf8PreserveBom(Uint8List.sublistView(data, cursor, cursor + mLen)) : '';
      cursor += mLen;
      final bytes = Uint8List.sublistView(data, cursor, cursor + dLen);
      cursor += dLen;
      files.add(PasteFile(name: name, mime: mime, bytes: bytes));
    }
  }
  return (text: text, html: html, files: files, truncated: truncated);
}
