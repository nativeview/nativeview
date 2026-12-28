/// Shared cross-platform text highlight wire codec (`nv.text_highlight` / `nv.res.text_highlights`),
/// light/dark color policy, canonical touch drag handle geometry, UTF-8 <-> UTF-16 offset
/// conversion, surrogate/grapheme-safe stepping, and generation-safe multi-node canvas selection
/// state machine for Flutter hosts (single-sourced with `nativeview-layout`).
library;

import 'dart:typed_data' show Uint8List;

import '../codec/key64.dart' show Key64, read32LE;
import '../generated/nv_tables.generated.dart' show NvUserSelect, VisualTable;
import 'reader.dart' show SceneReader;

/// Flat resource kind key for `nv.res.text_highlights`.
const Key64 nvTextHighlightsResKind = VisualTable.textHighlightsResourceKind;

const int nvTextHighlightKindSelection = 0;
const int nvTextHighlightKindFindPassive = 1;
const int nvTextHighlightKindFindActive = 2;

const int nvTextHighlightFlagStartHandle = 1 << 0;
const int nvTextHighlightFlagEndHandle = 1 << 1;
const int nvTextHighlightFlagDarkScheme = 1 << 2;

const double nvSelectionHandleKnobRadius = 5.5;
const double nvSelectionHandleStemWidth = 2.0;
const double nvSelectionHandleHitRadius = 18.0;

int _packRgba(int r, int g, int b, int a) => r | (g << 8) | (b << 16) | (a << 24);

final int nvSelectionFillLight = _packRgba(10, 132, 255, 66);
final int nvSelectionFillDark = _packRgba(64, 156, 255, 96);
final int nvSelectionHandleLight = _packRgba(0, 122, 255, 255);
final int nvSelectionHandleDark = _packRgba(10, 132, 255, 255);
final int nvFindPassiveFillLight = _packRgba(255, 214, 10, 115);
final int nvFindPassiveFillDark = _packRgba(255, 214, 10, 92);
final int nvFindActiveFillLight = _packRgba(255, 149, 0, 178);
final int nvFindActiveFillDark = _packRgba(255, 159, 10, 168);

/// Resolves the packed RGBA8888 fill color for highlight [kind] under [dark] mode.
int nvResolveHighlightColor(int kind, int explicitRgba, {required bool dark}) {
  if (explicitRgba != 0) return explicitRgba;
  return switch (kind) {
    nvTextHighlightKindSelection => dark ? nvSelectionFillDark : nvSelectionFillLight,
    nvTextHighlightKindFindPassive => dark ? nvFindPassiveFillDark : nvFindPassiveFillLight,
    nvTextHighlightKindFindActive => dark ? nvFindActiveFillDark : nvFindActiveFillLight,
    _ => dark ? nvSelectionFillDark : nvSelectionFillLight,
  };
}

/// Returns the packed RGBA8888 touch handle accent color for [dark] mode.
int nvSelectionHandleColor({required bool dark}) =>
    dark ? nvSelectionHandleDark : nvSelectionHandleLight;

/// One decoded UTF-8 text highlight span.
final class NvTextHighlightSpan {
  const NvTextHighlightSpan({
    required this.startByte,
    required this.endByte,
    required this.kind,
    this.flags = 0,
    this.color = 0,
  });

  final int startByte;
  final int endByte;
  final int kind;
  final int flags;
  final int color;

  bool get showStartHandle => (flags & nvTextHighlightFlagStartHandle) != 0;
  bool get showEndHandle => (flags & nvTextHighlightFlagEndHandle) != 0;
  bool get isDark => (flags & nvTextHighlightFlagDarkScheme) != 0;
}

/// Decodes `nv.res.text_highlights` wire bytes (returns empty list on invalid payload).
List<NvTextHighlightSpan> nvDecodeTextHighlights(Uint8List? bytes) {
  if (bytes == null || bytes.length < 4 || (bytes.length & 3) != 0) {
    return const <NvTextHighlightSpan>[];
  }
  final count = read32LE(bytes, 0);
  if (count > 4096 || bytes.length != (1 + count * 4) * 4) {
    return const <NvTextHighlightSpan>[];
  }
  final out = <NvTextHighlightSpan>[];
  for (var i = 0; i < count; i++) {
    final base = (1 + i * 4) * 4;
    final start = read32LE(bytes, base);
    final end = read32LE(bytes, base + 4);
    final meta = read32LE(bytes, base + 8);
    final color = read32LE(bytes, base + 12);
    final kind = meta & 0xFF;
    if (kind > nvTextHighlightKindFindActive || (meta >>> 16) != 0) {
      return const <NvTextHighlightSpan>[];
    }
    out.add(NvTextHighlightSpan(
      startByte: start,
      endByte: end,
      kind: kind,
      flags: (meta >>> 8) & 0xFF,
      color: color,
    ));
  }
  return out;
}

/// Reads `Visual::text_highlights` resource id for node [index] (`0` when absent).
int nvReadTextHighlightRes(SceneReader s, int index) {
  final tbl = s.findTable(VisualTable.key);
  if (tbl == null) return 0;
  final row = s.rowOf(tbl, index);
  if (row < 0) return 0;
  return tbl.resource(row, VisualTable.textHighlights);
}

/// One visual highlight rectangle in content-box local points.
typedef NvHighlightRect = ({double x, double y, double width, double height});

/// Canonical touch drag handle geometry matching `nativeview_layout::SelectionHandleGeometry`.
final class NvSelectionHandleGeom {
  const NvSelectionHandleGeom({
    required this.isStart,
    required this.x,
    required this.topY,
    required this.bottomY,
    required this.knobCx,
    required this.knobCy,
    this.knobRadius = nvSelectionHandleKnobRadius,
    this.stemWidth = nvSelectionHandleStemWidth,
    required this.rtl,
  });

  final bool isStart;
  final double x;
  final double topY;
  final double bottomY;
  final double knobCx;
  final double knobCy;
  final double knobRadius;
  final double stemWidth;
  final bool rtl;
}

/// Single-sourced touch handle placement from explicit logical endpoint carets (bidi-safe).
({NvSelectionHandleGeom? start, NvSelectionHandleGeom? end}) nvComputeSelectionHandlesAt({
  required double startX, required double startTop, required double startBottom, required bool startRtl,
  required double endX, required double endTop, required double endBottom, required bool endRtl,
  required bool showStart, required bool showEnd,
}) {
  const r = nvSelectionHandleKnobRadius, sw = nvSelectionHandleStemWidth;
  return (
    start: showStart ? NvSelectionHandleGeom(isStart: true, x: startX, topY: startTop, bottomY: startBottom, knobCx: startX, knobCy: startTop - r, knobRadius: r, stemWidth: sw, rtl: startRtl) : null,
    end: showEnd ? NvSelectionHandleGeom(isStart: false, x: endX, topY: endTop, bottomY: endBottom, knobCx: endX, knobCy: endBottom + r, knobRadius: r, stemWidth: sw, rtl: endRtl) : null,
  );
}

/// Returns `true` when content-local `(lx, ly)` lands within touch-slop of [h].
bool nvHitTestSelectionHandle(NvSelectionHandleGeom h, double lx, double ly) {
  if (!lx.isFinite || !ly.isFinite) return false;
  final dx = lx - h.knobCx, dy = ly - h.knobCy;
  if (dx * dx + dy * dy <= nvSelectionHandleHitRadius * nvSelectionHandleHitRadius) return true;
  final cy = ly.clamp(h.topY, h.bottomY);
  return (lx - h.x).abs() <= nvSelectionHandleHitRadius * 0.65 && (ly - cy).abs() <= nvSelectionHandleHitRadius * 0.5;
}

/// Single-sourced touch handle placement matching `nativeview_layout::compute_selection_handles`.
({NvSelectionHandleGeom? start, NvSelectionHandleGeom? end}) nvComputeSelectionHandles(
  List<NvHighlightRect> rects, {
  required bool startRtl,
  required bool endRtl,
  required bool showStart,
  required bool showEnd,
}) {
  if (rects.isEmpty) return (start: null, end: null);
  final first = rects.first;
  final last = rects.last;
  return nvComputeSelectionHandlesAt(
    startX: startRtl ? first.x + first.width : first.x,
    startTop: first.y,
    startBottom: first.y + first.height,
    startRtl: startRtl,
    endX: endRtl ? last.x : last.x + last.width,
    endTop: last.y,
    endBottom: last.y + last.height,
    endRtl: endRtl,
    showStart: showStart,
    showEnd: showEnd,
  );
}

/// Clamps [u16Offset] to a valid UTF-16 code-point boundary (never splitting surrogate pairs).
int nvClampUtf16Boundary(String text, int u16Offset) {
  var i = u16Offset.clamp(0, text.length);
  if (i > 0 && i < text.length) {
    final cu = text.codeUnitAt(i);
    if (cu >= 0xDC00 && cu <= 0xDFFF) {
      final prev = text.codeUnitAt(i - 1);
      if (prev >= 0xD800 && prev <= 0xDBFF) i -= 1;
    }
  }
  return i;
}

bool _isExtendRune(int cp) =>
    (cp >= 0x0300 && cp <= 0x036F) || (cp >= 0x0591 && cp <= 0x05BD) || cp == 0x05BF ||
    cp == 0x05C1 || cp == 0x05C2 || cp == 0x05C4 || cp == 0x05C5 || cp == 0x05C7 ||
    (cp >= 0x064B && cp <= 0x065F) || cp == 0x0670 || (cp >= 0x0900 && cp <= 0x0903) ||
    (cp >= 0x093A && cp <= 0x094F) || (cp >= 0x0951 && cp <= 0x0957) || cp == 0x0E31 ||
    (cp >= 0x0E34 && cp <= 0x0E3A) || (cp >= 0x0E47 && cp <= 0x0E4E) ||
    (cp >= 0x1AB0 && cp <= 0x1AFF) || (cp >= 0x1DC0 && cp <= 0x1DFF) ||
    (cp >= 0x20D0 && cp <= 0x20FF) || (cp >= 0xFE00 && cp <= 0xFE0F) ||
    (cp >= 0xFE20 && cp <= 0xFE2F) || (cp >= 0x1F3FB && cp <= 0x1F3FF) ||
    (cp >= 0xE0100 && cp <= 0xE01EF) || cp == 0x200D;

(int cp, int next) _decodeRuneAt(String s, int i) {
  final cu = s.codeUnitAt(i);
  if (cu >= 0xD800 && cu <= 0xDBFF && i + 1 < s.length) {
    final lo = s.codeUnitAt(i + 1);
    if (lo >= 0xDC00 && lo <= 0xDFFF) {
      return (0x10000 + ((cu - 0xD800) << 10) + (lo - 0xDC00), i + 2);
    }
  }
  return (cu, i + 1);
}

bool _isRegionalIndicator(int cp) => cp >= 0x1F1E6 && cp <= 0x1F1FF;

/// Steps forward one extended grapheme cluster in UTF-16 [text] without splitting surrogates/RI/ZWJ.
int nvStepGraphemeRight(String text, int u16Offset) {
  var pos = nvClampUtf16Boundary(text, u16Offset);
  if (pos >= text.length) return text.length;
  final (cp0, next0) = _decodeRuneAt(text, pos);
  pos = next0;
  if (cp0 == 0x0D && pos < text.length && text.codeUnitAt(pos) == 0x0A) return pos + 1;
  if (_isRegionalIndicator(cp0) && pos < text.length) {
    final (cp1, next1) = _decodeRuneAt(text, pos);
    if (_isRegionalIndicator(cp1)) pos = next1;
  }
  var prevZwj = cp0 == 0x200D;
  while (pos < text.length) {
    final (cp, next) = _decodeRuneAt(text, pos);
    if (prevZwj || _isExtendRune(cp)) { pos = next; prevZwj = cp == 0x200D; continue; }
    break;
  }
  return pos;
}

/// Steps backward one extended grapheme cluster in UTF-16 [text].
int nvStepGraphemeLeft(String text, int u16Offset) {
  final target = nvClampUtf16Boundary(text, u16Offset);
  if (target <= 0) return 0;
  var prev = 0;
  var cur = 0;
  while (cur < target) {
    prev = cur;
    cur = nvStepGraphemeRight(text, cur);
    if (cur == prev) break;
  }
  return prev;
}

/// Converts a UTF-8 byte offset within [text] to a Dart UTF-16 code-unit index.
int nvUtf8ByteToUtf16Index(String text, int byteOffset) {
  if (byteOffset <= 0 || text.isEmpty) return 0;
  var bytes = 0;
  var u16 = 0;
  while (u16 < text.length && bytes < byteOffset) {
    final cu = text.codeUnitAt(u16);
    if (cu < 0x80) { bytes += 1; u16 += 1; }
    else if (cu < 0x800) { bytes += 2; u16 += 1; }
    else if (cu >= 0xD800 && cu <= 0xDBFF && u16 + 1 < text.length) { bytes += 4; u16 += 2; }
    else { bytes += 3; u16 += 1; }
  }
  return nvClampUtf16Boundary(text, u16);
}

/// Converts a Dart UTF-16 code-unit index within [text] to its UTF-8 byte offset.
int nvUtf16IndexToUtf8Byte(String text, int u16Index) {
  final limit = nvClampUtf16Boundary(text, u16Index);
  var bytes = 0;
  var i = 0;
  while (i < limit) {
    final cu = text.codeUnitAt(i);
    if (cu < 0x80) { bytes += 1; i += 1; }
    else if (cu < 0x800) { bytes += 2; i += 1; }
    else if (cu >= 0xD800 && cu <= 0xDBFF && i + 1 < limit) { bytes += 4; i += 2; }
    else { bytes += 3; i += 1; }
  }
  return bytes;
}

/// One selectable canvas text node snapshot for host-side drag-to-select & keyboard selection.
final class NvSelectableTextNode {
  const NvSelectableTextNode({
    required this.nodeId,
    required this.text,
    required this.userSelect,
  });

  final int nodeId;
  final String text;
  final int userSelect;

  bool get isSelectable => userSelect == NvUserSelect.text || userSelect == NvUserSelect.all;
}

/// Generation-safe multi-node canvas selection state machine for Flutter canvas hosts.
final class NvCanvasTextSelection {
  bool _hasSelection = false;
  bool _dragging = false;
  bool _handleDrag = false;
  bool _touchHandles = false;
  int _granularity = 0;
  int _clickCount = 0;
  int _lastPressUs = 0;
  double _lastX = 0;
  double _lastY = 0;
  int _lastNodeId = 0;
  int _originStartNodeId = 0;
  int _originStartOffset = 0;
  int _originEndNodeId = 0;
  int _originEndOffset = 0;
  int _anchorNodeId = 0;
  int _anchorOffset = 0;
  int _focusNodeId = 0;
  int _focusOffset = 0;

  bool get isActive =>
      _hasSelection && (_anchorNodeId != _focusNodeId || _anchorOffset != _focusOffset);
  bool get isDragging => _dragging;
  bool get isDraggingHandle => _dragging && _handleDrag;
  bool get showTouchHandles => _touchHandles;

  void clear() {
    _hasSelection = false;
    _dragging = false;
    _handleDrag = false;
    _touchHandles = false;
    _granularity = 0;
    _clickCount = 0;
  }

  int _findIndex(List<NvSelectableTextNode> nodes, int nodeId) {
    for (var i = 0; i < nodes.length; i++) {
      if (nodes[i].nodeId == nodeId) return i;
    }
    return -1;
  }

  bool beginPress(
    List<NvSelectableTextNode> nodes,
    int nodeIdx,
    int utf16Offset, {
    required int timestampUs,
    required double x,
    required double y,
    required bool isTouch,
    bool shiftExtend = false,
  }) {
    if (nodeIdx < 0 || nodeIdx >= nodes.length || !nodes[nodeIdx].isSelectable) {
      final had = _hasSelection;
      clear();
      return had;
    }
    final node = nodes[nodeIdx];
    final clamped = nvClampUtf16Boundary(node.text, utf16Offset);
    if (shiftExtend && _hasSelection && _findIndex(nodes, _anchorNodeId) >= 0) {
      _touchHandles = isTouch;
      _dragging = true;
      _handleDrag = false;
      _granularity = 0;
      _focusNodeId = node.nodeId;
      _focusOffset = clamped;
      return true;
    }
    final consecutive = timestampUs > _lastPressUs &&
        (timestampUs - _lastPressUs) <= 450000 &&
        (x - _lastX).abs() <= 6.0 &&
        (y - _lastY).abs() <= 6.0 &&
        _lastNodeId == node.nodeId;
    _clickCount = consecutive ? (_clickCount + 1).clamp(1, 3) : 1;
    _lastPressUs = timestampUs;
    _lastX = x;
    _lastY = y;
    _lastNodeId = node.nodeId;
    _touchHandles = isTouch;
    _hasSelection = true;
    _dragging = true;
    _handleDrag = false;

    if (node.userSelect == NvUserSelect.all || _clickCount >= 3) {
      _granularity = 2;
      _originStartNodeId = node.nodeId;
      _originStartOffset = 0;
      _originEndNodeId = node.nodeId;
      _originEndOffset = node.text.length;
    } else if (_clickCount == 2) {
      _granularity = 1;
      final (ws, we) = _wordBounds(node.text, clamped);
      _originStartNodeId = node.nodeId;
      _originStartOffset = ws;
      _originEndNodeId = node.nodeId;
      _originEndOffset = we;
    } else {
      _granularity = 0;
      _originStartNodeId = node.nodeId;
      _originStartOffset = clamped;
      _originEndNodeId = node.nodeId;
      _originEndOffset = clamped;
    }
    _anchorNodeId = _originStartNodeId;
    _anchorOffset = _originStartOffset;
    _focusNodeId = _originEndNodeId;
    _focusOffset = _originEndOffset;
    return true;
  }

  bool get hasAnchor => _hasSelection;
  bool get touchHandles => _touchHandles;
  bool get isHandleDrag => _handleDrag;
  double _handleOffsetX = 0.0;
  double _handleOffsetY = 0.0;

  (double, double) adjustDragPoint(double x, double y) =>
      _handleDrag ? (x - _handleOffsetX, y - _handleOffsetY) : (x, y);

  bool beginHandleDrag(List<NvSelectableTextNode> nodes, {required bool isStart, double offsetX = 0.0, double offsetY = 0.0}) {
    final ord = _ordered(nodes);
    if (ord == null) return false;
    final (sn, so, en, eo) = ord;
    final startId = nodes[sn].nodeId, endId = nodes[en].nodeId;
    _anchorNodeId = isStart ? endId : startId; _anchorOffset = isStart ? eo : so;
    _focusNodeId = isStart ? startId : endId; _focusOffset = isStart ? so : eo;
    _dragging = true; _handleDrag = true; _touchHandles = true;
    _handleOffsetX = offsetX; _handleOffsetY = offsetY;
    return true;
  }

  bool updateDrag(List<NvSelectableTextNode> nodes, int nodeIdx, int utf16Offset) {
    if (!_dragging || nodeIdx < 0 || nodeIdx >= nodes.length || !nodes[nodeIdx].isSelectable) {
      return false;
    }
    final ancIdx = _findIndex(nodes, _anchorNodeId);
    if (ancIdx < 0) {
      clear();
      return true;
    }
    final node = nodes[nodeIdx];
    final clamped = nvClampUtf16Boundary(node.text, utf16Offset);
    if (_handleDrag || _granularity == 0) {
      final nextOff = node.userSelect == NvUserSelect.all
          ? (nodeIdx < ancIdx ? 0 : node.text.length)
          : clamped;
      if (node.nodeId == _focusNodeId && nextOff == _focusOffset) return false;
      _focusNodeId = node.nodeId;
      _focusOffset = nextOff;
      return true;
    }
    final origIdx = _findIndex(nodes, _originStartNodeId);
    if (origIdx < 0) return false;
    final beforeOrigin = nodeIdx < origIdx || (nodeIdx == origIdx && clamped < _originStartOffset);
    if (_granularity == 1 && node.userSelect != NvUserSelect.all) {
      final (ws, we) = _wordBounds(node.text, clamped);
      _anchorNodeId = beforeOrigin ? _originEndNodeId : _originStartNodeId;
      _anchorOffset = beforeOrigin ? _originEndOffset : _originStartOffset;
      _focusNodeId = node.nodeId;
      _focusOffset = beforeOrigin ? ws : we;
    } else {
      _anchorNodeId = beforeOrigin ? _originEndNodeId : _originStartNodeId;
      _anchorOffset = beforeOrigin ? _originEndOffset : _originStartOffset;
      _focusNodeId = node.nodeId;
      _focusOffset = beforeOrigin ? 0 : node.text.length;
    }
    return true;
  }

  void endDrag() { _dragging = false; _handleDrag = false; _handleOffsetX = 0.0; _handleOffsetY = 0.0; }

  bool selectAll(List<NvSelectableTextNode> nodes) {
    var first = -1;
    var last = -1;
    for (var i = 0; i < nodes.length; i++) {
      if (!nodes[i].isSelectable) continue;
      if (first < 0) first = i;
      last = i;
    }
    if (first < 0) return false;
    _hasSelection = true;
    _dragging = false;
    _handleDrag = false;
    _anchorNodeId = nodes[first].nodeId;
    _anchorOffset = 0;
    _focusNodeId = nodes[last].nodeId;
    _focusOffset = nodes[last].text.length;
    return true;
  }

  bool extendShiftKey(List<NvSelectableTextNode> nodes, String key) {
    if (!_hasSelection) return false;
    final fi = _findIndex(nodes, _focusNodeId);
    if (fi < 0) { clear(); return true; }
    final text = nodes[fi].text;
    final cur = nvClampUtf16Boundary(text, _focusOffset);
    switch (key) {
      case 'ArrowLeft':
        if (cur > 0) { _focusOffset = nvStepGraphemeLeft(text, cur); return true; }
        for (var i = fi - 1; i >= 0; i--) {
          if (nodes[i].isSelectable) { _focusNodeId = nodes[i].nodeId; _focusOffset = nodes[i].text.length; return true; }
        }
        return false;
      case 'ArrowRight':
        if (cur < text.length) { _focusOffset = nvStepGraphemeRight(text, cur); return true; }
        for (var i = fi + 1; i < nodes.length; i++) {
          if (nodes[i].isSelectable) { _focusNodeId = nodes[i].nodeId; _focusOffset = 0; return true; }
        }
        return false;
      case 'ArrowUp':
        for (var i = fi - 1; i >= 0; i--) {
          if (nodes[i].isSelectable) { _focusNodeId = nodes[i].nodeId; _focusOffset = nvClampUtf16Boundary(nodes[i].text, cur); return true; }
        }
        _focusOffset = 0; return true;
      case 'ArrowDown':
        for (var i = fi + 1; i < nodes.length; i++) {
          if (nodes[i].isSelectable) { _focusNodeId = nodes[i].nodeId; _focusOffset = nvClampUtf16Boundary(nodes[i].text, cur); return true; }
        }
        _focusOffset = text.length; return true;
      case 'Home': _focusOffset = 0; return true;
      case 'End': _focusOffset = text.length; return true;
      default: return false;
    }
  }

  String selectedText(List<NvSelectableTextNode> nodes) {
    final ord = _ordered(nodes);
    if (ord == null) return '';
    final (sn, so, en, eo) = ord;
    final buf = StringBuffer();
    var wrote = false;
    for (var i = sn; i <= en && i < nodes.length; i++) {
      if (!nodes[i].isSelectable) continue;
      final t = nodes[i].text;
      final s = i == sn ? nvClampUtf16Boundary(t, so) : 0;
      final e = i == en ? nvClampUtf16Boundary(t, eo) : t.length;
      if (s > e) continue;
      if (wrote) buf.write('\n');
      buf.write(t.substring(s, e));
      wrote = true;
    }
    return buf.toString();
  }

  /// Visits every selected node's highlight span in a single O(selected_nodes) pass.
  void forEachSelectedSpan(List<NvSelectableTextNode> nodes, void Function(int nodeId, int startByte, int endByte, int flags) visit) {
    final ord = _ordered(nodes);
    if (ord == null) return;
    final (sn, so, en, eo) = ord;
    var firstSel = -1, lastSel = -1;
    for (var i = sn; i <= en && i < nodes.length; i++) {
      if (!nodes[i].isSelectable) continue;
      if (firstSel < 0) firstSel = i;
      lastSel = i;
    }
    if (firstSel < 0) return;
    for (var i = firstSel; i <= lastSel; i++) {
      if (!nodes[i].isSelectable) continue;
      final text = nodes[i].text;
      final sU16 = i == sn ? nvClampUtf16Boundary(text, so) : 0;
      final eU16 = i == en ? nvClampUtf16Boundary(text, eo) : text.length;
      if (sU16 >= eU16) continue;
      final flags = (_touchHandles && i == firstSel ? nvTextHighlightFlagStartHandle : 0) |
          (_touchHandles && i == lastSel ? nvTextHighlightFlagEndHandle : 0);
      visit(nodes[i].nodeId, nvUtf16IndexToUtf8Byte(text, sU16), nvUtf16IndexToUtf8Byte(text, eU16), flags);
    }
  }

  NvTextHighlightSpan? spanForNode(List<NvSelectableTextNode> nodes, int nodeId, {required bool dark}) {
    NvTextHighlightSpan? found;
    forEachSelectedSpan(nodes, (id, s, e, f) {
      if (id == nodeId) {
        found = NvTextHighlightSpan(startByte: s, endByte: e, kind: nvTextHighlightKindSelection, flags: f | (dark ? nvTextHighlightFlagDarkScheme : 0));
      }
    });
    return found;
  }

  (int, int, int, int)? _ordered(List<NvSelectableTextNode> nodes) {
    if (!_hasSelection) return null;
    final ai = _findIndex(nodes, _anchorNodeId);
    final fi = _findIndex(nodes, _focusNodeId);
    if (ai < 0 || fi < 0) return null;
    final ao = nvClampUtf16Boundary(nodes[ai].text, _anchorOffset);
    final fo = nvClampUtf16Boundary(nodes[fi].text, _focusOffset);
    if (ai == fi && ao == fo) return null;
    if (ai < fi || (ai == fi && ao <= fo)) return (ai, ao, fi, fo);
    return (fi, fo, ai, ao);
  }

  static bool _isWord(int cu) =>
      (cu >= 0x30 && cu <= 0x39) ||
      (cu >= 0x41 && cu <= 0x5A) ||
      (cu >= 0x61 && cu <= 0x7A) ||
      cu == 0x5F ||
      cu >= 0x80;

  static (int, int) _wordBounds(String s, int off) {
    if (s.isEmpty) return (0, 0);
    final idx = nvClampUtf16Boundary(s, off.clamp(0, s.length - 1));
    final want = _isWord(s.codeUnitAt(idx));
    var a = idx;
    while (a > 0) {
      final p = nvStepGraphemeLeft(s, a);
      if (_isWord(s.codeUnitAt(p)) == want) {
        a = p;
      } else {
        break;
      }
    }
    var b = nvStepGraphemeRight(s, idx);
    while (b < s.length && _isWord(s.codeUnitAt(b)) == want) {
      b = nvStepGraphemeRight(s, b);
    }
    return (a, b);
  }
}
