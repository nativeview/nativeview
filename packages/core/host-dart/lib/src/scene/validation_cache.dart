import 'dart:typed_data';

import '../codec/key64.dart';
import '../codec/utf8.dart';
import 'reader.dart'
    show
        SceneErrorKind,
        SceneException,
        paragraphFlagStoreTextSlab,
        paragraphNone,
        paragraphSpanWords,
        textRunWords;

/// Per-session validation cache for `SceneReader`.
///
/// Skips O(`text_slab_len`) UTF-8 validation and O(`node_capacity + paragraphs`) paragraph slab
/// validation on steady-state frames when `sceneEpoch`, the monotonic non-zero producer epochs
/// (`textSlabEpoch` / `paragraphEpoch`), and every backing slab identity/address, byte offset,
/// and length match the previously accepted frame. Any rejected frame resets the cache immediately.
final class SceneValidationCache {
  bool _valid = false;
  int _sceneEpoch = 0;
  Key64 _textSlabEpoch = const Key64(0, 0);
  int _textSlabAddr = 0;
  TypedData? _textSlabRef;
  int _textSlabLen = 0;

  Key64 _paragraphEpoch = const Key64(0, 0);
  int _nodeCapacity = 0;
  int _n2pAddr = 0;
  TypedData? _n2pRef;
  int _n2pLen = 0;
  int _paraAddr = 0;
  TypedData? _paraRef;
  int _paraLen = 0;
  int _runAddr = 0;
  TypedData? _runRef;
  int _runLen = 0;
  int _paraTextAddr = 0;
  TypedData? _paraTextRef;
  int _paraTextLen = 0;

  bool lastTextSlabCached = false;
  bool lastParagraphCached = false;

  bool get valid => _valid;

  void reset() {
    _valid = false;
    _sceneEpoch = 0;
    _textSlabEpoch = const Key64(0, 0);
    _textSlabAddr = 0;
    _textSlabRef = null;
    _textSlabLen = 0;
    _paragraphEpoch = const Key64(0, 0);
    _nodeCapacity = 0;
    _n2pAddr = 0;
    _n2pRef = null;
    _n2pLen = 0;
    _paraAddr = 0;
    _paraRef = null;
    _paraLen = 0;
    _runAddr = 0;
    _runRef = null;
    _runLen = 0;
    _paraTextAddr = 0;
    _paraTextRef = null;
    _paraTextLen = 0;
    lastTextSlabCached = false;
    lastParagraphCached = false;
  }

  static bool _isZero(Key64 k) => k.lo == 0 && k.hi == 0;

  static bool _sameSlab(
    int cachedAddr,
    TypedData? cachedRef,
    int cachedLen,
    int addr,
    TypedData slab,
    int len,
  ) {
    if (cachedLen != len || cachedAddr != addr) return false;
    if (addr != 0 || len == 0) return true;
    return identical(cachedRef, slab);
  }

  bool matchesTextSlab(int sceneEpoch, Key64 textSlabEpoch, Uint8List textSlab, int addr) {
    return _valid &&
        _sceneEpoch == sceneEpoch &&
        !_isZero(textSlabEpoch) &&
        _textSlabEpoch == textSlabEpoch &&
        _sameSlab(_textSlabAddr, _textSlabRef, _textSlabLen, addr, textSlab, textSlab.length);
  }

  bool matchesParagraphs({
    required bool textSlabMatched,
    required Key64 paragraphEpoch,
    required int nodeCapacity,
    required Uint32List nodeToParagraph,
    required int n2pAddr,
    required Uint32List paragraphs,
    required int paraAddr,
    required Uint32List paragraphRuns,
    required int runAddr,
    required Uint8List paragraphText,
    required int paraTextAddr,
  }) {
    return textSlabMatched &&
        !_isZero(paragraphEpoch) &&
        _paragraphEpoch == paragraphEpoch &&
        _nodeCapacity == nodeCapacity &&
        _sameSlab(_n2pAddr, _n2pRef, _n2pLen, n2pAddr, nodeToParagraph, nodeToParagraph.length) &&
        _sameSlab(_paraAddr, _paraRef, _paraLen, paraAddr, paragraphs, paragraphs.length) &&
        _sameSlab(_runAddr, _runRef, _runLen, runAddr, paragraphRuns, paragraphRuns.length) &&
        _sameSlab(_paraTextAddr, _paraTextRef, _paraTextLen, paraTextAddr, paragraphText, paragraphText.length);
  }

  void commit({
    required int sceneEpoch,
    required Key64 textSlabEpoch,
    required Uint8List textSlab,
    required int textSlabAddr,
    required Key64 paragraphEpoch,
    required int nodeCapacity,
    required Uint32List nodeToParagraph,
    required int n2pAddr,
    required Uint32List paragraphs,
    required int paraAddr,
    required Uint32List paragraphRuns,
    required int runAddr,
    required Uint8List paragraphText,
    required int paraTextAddr,
    required bool textSlabCached,
    required bool paragraphCached,
  }) {
    _valid = true;
    _sceneEpoch = sceneEpoch;
    _textSlabEpoch = textSlabEpoch;
    _textSlabAddr = textSlabAddr;
    _textSlabRef = textSlabAddr == 0 && textSlab.isNotEmpty ? textSlab : null;
    _textSlabLen = textSlab.length;
    _paragraphEpoch = paragraphEpoch;
    _nodeCapacity = nodeCapacity;
    _n2pAddr = n2pAddr;
    _n2pRef = n2pAddr == 0 && nodeToParagraph.isNotEmpty ? nodeToParagraph : null;
    _n2pLen = nodeToParagraph.length;
    _paraAddr = paraAddr;
    _paraRef = paraAddr == 0 && paragraphs.isNotEmpty ? paragraphs : null;
    _paraLen = paragraphs.length;
    _runAddr = runAddr;
    _runRef = runAddr == 0 && paragraphRuns.isNotEmpty ? paragraphRuns : null;
    _runLen = paragraphRuns.length;
    _paraTextAddr = paraTextAddr;
    _paraTextRef = paraTextAddr == 0 && paragraphText.isNotEmpty ? paragraphText : null;
    _paraTextLen = paragraphText.length;
    lastTextSlabCached = textSlabCached;
    lastParagraphCached = paragraphCached;
  }
}

bool _isUtf8Boundary(Uint8List slab, int at) => at == slab.length || (slab[at] & 0xC0) != 0x80;

/// Validates `textSlab` UTF-8 unless [cache] already validated this exact epoch and slab.
/// Returns `true` when validation was satisfied from [cache].
bool validateTextSlabWithCache(
  SceneValidationCache? cache,
  int sceneEpoch,
  Key64 textSlabEpoch,
  Uint8List textSlab,
  int textSlabAddr,
) {
  final matched = cache?.matchesTextSlab(sceneEpoch, textSlabEpoch, textSlab, textSlabAddr) ?? false;
  if (!matched && !isValidUtf8(textSlab)) {
    throw const SceneException(SceneErrorKind.invalidUtf8, 'textSlab');
  }
  return matched;
}

/// Validates paragraph slabs unless [cache] already validated this exact epoch and backing slabs.
/// Returns `true` when validation was satisfied from [cache].
bool validateParagraphsWithCache({
  required SceneValidationCache? cache,
  required bool textSlabMatched,
  required Key64 paragraphEpoch,
  required int nodeCapacity,
  required Uint8List textSlab,
  required Uint32List nodeToParagraph,
  required int n2pAddr,
  required Uint32List paragraphs,
  required int paraAddr,
  required Uint32List paragraphRuns,
  required int runAddr,
  required Uint8List paragraphText,
  required int paraTextAddr,
}) {
  final matched = cache?.matchesParagraphs(
        textSlabMatched: textSlabMatched,
        paragraphEpoch: paragraphEpoch,
        nodeCapacity: nodeCapacity,
        nodeToParagraph: nodeToParagraph,
        n2pAddr: n2pAddr,
        paragraphs: paragraphs,
        paraAddr: paraAddr,
        paragraphRuns: paragraphRuns,
        runAddr: runAddr,
        paragraphText: paragraphText,
        paraTextAddr: paraTextAddr,
      ) ??
      false;
  if (matched) return true;
  if (paragraphText.isNotEmpty && !isValidUtf8(paragraphText)) {
    throw const SceneException(SceneErrorKind.invalidUtf8, 'paragraphText');
  }
  final pCount = paragraphs.length ~/ paragraphSpanWords;
  final rCount = paragraphRuns.length ~/ textRunWords;
  for (var i = 0; i < nodeToParagraph.length && i < nodeCapacity; i++) {
    final slot = nodeToParagraph[i];
    if (slot != paragraphNone && slot >= pCount) {
      throw SceneException(SceneErrorKind.invalidParagraph, 'nodeToParagraph[$i] = $slot >= $pCount');
    }
  }
  for (var p = 0; p < pCount; p++) {
    final pb = p * paragraphSpanWords;
    final tOff = paragraphs[pb + 1];
    final tLen = paragraphs[pb + 2];
    final rOff = paragraphs[pb + 3];
    final rLen = paragraphs[pb + 4];
    final flags = (paragraphs[pb + 7] >>> 8) & 0xFF;
    final slab = (flags & paragraphFlagStoreTextSlab) != 0 ? textSlab : paragraphText;
    if (tOff > slab.length ||
        tLen > slab.length - tOff ||
        !_isUtf8Boundary(slab, tOff) ||
        !_isUtf8Boundary(slab, tOff + tLen)) {
      throw SceneException(SceneErrorKind.invalidParagraph, 'paragraph $p text [$tOff, +$tLen) outside ${slab.length}');
    }
    final fOff = paragraphs[pb + 8];
    final fLen = paragraphs[pb + 9];
    if (fOff > slab.length ||
        fLen > slab.length - fOff ||
        !_isUtf8Boundary(slab, fOff) ||
        !_isUtf8Boundary(slab, fOff + fLen)) {
      throw SceneException(
          SceneErrorKind.invalidParagraph, 'paragraph $p full text [$fOff, +$fLen) outside ${slab.length}');
    }
    if (rOff > rCount || rLen > rCount - rOff || (tLen == 0 && rLen > 0)) {
      throw SceneException(SceneErrorKind.invalidParagraph, 'paragraph $p runs [$rOff, +$rLen) outside $rCount');
    }
    var cursor = 0;
    for (var k = 0; k < rLen; k++) {
      final rb = (rOff + k) * textRunWords;
      final rtOff = paragraphRuns[rb];
      final rtLen = paragraphRuns[rb + 1];
      if (rtOff != cursor || rtLen > tLen - cursor) {
        throw SceneException(SceneErrorKind.invalidParagraph, 'paragraph $p run $k non-contiguous [$rtOff, +$rtLen)');
      }
      cursor += rtLen;
      if (!_isUtf8Boundary(slab, tOff + cursor)) {
        throw SceneException(SceneErrorKind.invalidParagraph, 'paragraph $p run $k splits UTF-8 code point');
      }
      final ffOff = paragraphRuns[rb + 8];
      final ffLen = paragraphRuns[rb + 9];
      if (ffOff > textSlab.length ||
          ffLen > textSlab.length - ffOff ||
          !_isUtf8Boundary(textSlab, ffOff) ||
          !_isUtf8Boundary(textSlab, ffOff + ffLen)) {
        throw SceneException(SceneErrorKind.invalidParagraph, 'paragraph $p run $k fontFamily [$ffOff, +$ffLen)');
      }
    }
    if (cursor != tLen) {
      throw SceneException(SceneErrorKind.invalidParagraph, 'paragraph $p runs cover $cursor of $tLen bytes');
    }
  }
  return false;
}
