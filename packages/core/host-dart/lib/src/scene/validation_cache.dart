import 'dart:typed_data';

import '../codec/key64.dart';

/// Optional native C pointer addresses for FFI-backed scene slabs (`0` for pure-Dart typed lists).
///
/// Dart FFI's `Pointer.asTypedList` allocates a fresh wrapper object per call even when the
/// underlying C pointer is unchanged, so FFI callers pass native addresses here for O(1) identity
/// matching across steady-state frames.
final class SceneSlabAddresses {
  const SceneSlabAddresses({
    this.textSlab = 0,
    this.nodeToParagraph = 0,
    this.paragraphs = 0,
    this.paragraphRuns = 0,
    this.paragraphText = 0,
  });

  final int textSlab;
  final int nodeToParagraph;
  final int paragraphs;
  final int paragraphRuns;
  final int paragraphText;
}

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
  ByteBuffer? _textSlabBuf;
  int _textSlabOff = 0;
  int _textSlabLen = 0;

  Key64 _paragraphEpoch = const Key64(0, 0);
  int _nodeCapacity = 0;
  int _n2pAddr = 0;
  ByteBuffer? _n2pBuf;
  int _n2pOff = 0;
  int _n2pLen = 0;
  int _paraAddr = 0;
  ByteBuffer? _paraBuf;
  int _paraOff = 0;
  int _paraLen = 0;
  int _runAddr = 0;
  ByteBuffer? _runBuf;
  int _runOff = 0;
  int _runLen = 0;
  int _paraTextAddr = 0;
  ByteBuffer? _paraTextBuf;
  int _paraTextOff = 0;
  int _paraTextLen = 0;

  bool lastTextSlabCached = false;
  bool lastParagraphCached = false;

  bool get valid => _valid;

  void reset() {
    _valid = false;
    _sceneEpoch = 0;
    _textSlabEpoch = const Key64(0, 0);
    _textSlabAddr = 0;
    _textSlabBuf = null;
    _textSlabOff = 0;
    _textSlabLen = 0;
    _paragraphEpoch = const Key64(0, 0);
    _nodeCapacity = 0;
    _n2pAddr = 0;
    _n2pBuf = null;
    _n2pOff = 0;
    _n2pLen = 0;
    _paraAddr = 0;
    _paraBuf = null;
    _paraOff = 0;
    _paraLen = 0;
    _runAddr = 0;
    _runBuf = null;
    _runOff = 0;
    _runLen = 0;
    _paraTextAddr = 0;
    _paraTextBuf = null;
    _paraTextOff = 0;
    _paraTextLen = 0;
    lastTextSlabCached = false;
    lastParagraphCached = false;
  }

  static bool _isZero(Key64 k) => k.lo == 0 && k.hi == 0;

  static bool _sameSlab(
    int cachedAddr,
    ByteBuffer? cachedBuf,
    int cachedOff,
    int cachedLen,
    int addr,
    TypedData slab,
    int len,
  ) {
    if (cachedLen != len || cachedAddr != addr) return false;
    if (addr != 0 || len == 0) return true;
    return identical(cachedBuf, slab.buffer) && cachedOff == slab.offsetInBytes;
  }

  bool matchesTextSlab(int sceneEpoch, Key64 textSlabEpoch, Uint8List textSlab, int addr) {
    return _valid &&
        _sceneEpoch == sceneEpoch &&
        !_isZero(textSlabEpoch) &&
        _textSlabEpoch == textSlabEpoch &&
        _sameSlab(_textSlabAddr, _textSlabBuf, _textSlabOff, _textSlabLen, addr, textSlab, textSlab.length);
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
        _sameSlab(_n2pAddr, _n2pBuf, _n2pOff, _n2pLen, n2pAddr, nodeToParagraph, nodeToParagraph.length) &&
        _sameSlab(_paraAddr, _paraBuf, _paraOff, _paraLen, paraAddr, paragraphs, paragraphs.length) &&
        _sameSlab(_runAddr, _runBuf, _runOff, _runLen, runAddr, paragraphRuns, paragraphRuns.length) &&
        _sameSlab(_paraTextAddr, _paraTextBuf, _paraTextOff, _paraTextLen, paraTextAddr, paragraphText, paragraphText.length);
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
    _textSlabBuf = textSlabAddr == 0 && textSlab.isNotEmpty ? textSlab.buffer : null;
    _textSlabOff = textSlabAddr == 0 && textSlab.isNotEmpty ? textSlab.offsetInBytes : 0;
    _textSlabLen = textSlab.length;
    _paragraphEpoch = paragraphEpoch;
    _nodeCapacity = nodeCapacity;
    _n2pAddr = n2pAddr;
    _n2pBuf = n2pAddr == 0 && nodeToParagraph.isNotEmpty ? nodeToParagraph.buffer : null;
    _n2pOff = n2pAddr == 0 && nodeToParagraph.isNotEmpty ? nodeToParagraph.offsetInBytes : 0;
    _n2pLen = nodeToParagraph.length;
    _paraAddr = paraAddr;
    _paraBuf = paraAddr == 0 && paragraphs.isNotEmpty ? paragraphs.buffer : null;
    _paraOff = paraAddr == 0 && paragraphs.isNotEmpty ? paragraphs.offsetInBytes : 0;
    _paraLen = paragraphs.length;
    _runAddr = runAddr;
    _runBuf = runAddr == 0 && paragraphRuns.isNotEmpty ? paragraphRuns.buffer : null;
    _runOff = runAddr == 0 && paragraphRuns.isNotEmpty ? paragraphRuns.offsetInBytes : 0;
    _runLen = paragraphRuns.length;
    _paraTextAddr = paraTextAddr;
    _paraTextBuf = paraTextAddr == 0 && paragraphText.isNotEmpty ? paragraphText.buffer : null;
    _paraTextOff = paraTextAddr == 0 && paragraphText.isNotEmpty ? paragraphText.offsetInBytes : 0;
    _paraTextLen = paragraphText.length;
    lastTextSlabCached = textSlabCached;
    lastParagraphCached = paragraphCached;
  }
}
