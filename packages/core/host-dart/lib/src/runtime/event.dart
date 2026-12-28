/// Uniform pointer-free 64-byte `NvEvent` value representation (web- and FFI-safe).
library;

import 'dart:typed_data';

import '../generated/nv_abi_const.generated.dart';
import '../codec/key64.dart';
import '../scene/table_reader.dart' show f32ToBits;

/// One borrowed file or image entry carried inside [RuntimeEvent.paste].
final class PasteFile {
  const PasteFile({required this.name, required this.mime, required this.bytes});
  final String name;
  final String mime;
  final Uint8List bytes;
}

const int _modMask = 0x1F;
const int _internalFramingMask =
    nvEventFlagUtf8Bytes | nvEventFlagInlineKeyUtf8 | nvEventFlagCustomNamed | nvEventFlagKeySplitBytes;

/// One uniform 64-byte `NvEvent` record with its decoded payload (web- and FFI-safe).
final class RuntimeEvent {
  const RuntimeEvent({
    required this.table,
    required this.event,
    this.surfaceId = 0,
    this.nodeId = 0,
    this.timestampUs = 0,
    Key64? timestamp,
    this.flags = 0,
    this.x = 0,
    this.y = 0,
    this.width = 0,
    this.height = 0,
    this.pointerId = 0,
    this.pointerButtons = 0,
    this.pointerType = 0,
    this.isPrimary = false,
    this.pointerExt,
    this.delta = 0,
    this.trackpadPhase,
    this.keyCode = 0,
    this.key = '',
    this.code = '',
    this.text = '',
    this.name = '',
    this.data,
    this.value,
    this.pasteText,
    this.pasteHtml,
    this.pasteFiles,
    this.pasteTruncated = false,
    List<int>? rawPayload,
    int p0 = 0,
    int p1 = 0,
    int p2 = 0,
    int p3 = 0,
    int p4 = 0,
    int p5 = 0,
    bool hasFlatPayload = false,
    bool hasUtf8Text = false,
    bool isRawTable = false,
  })  : _timestamp = timestamp,
        _rawPayload = rawPayload,
        payload0 = p0,
        payload1 = p1,
        payload2 = p2,
        payload3 = p3,
        payload4 = p4,
        payload5 = p5,
        _hasFlatPayload = hasFlatPayload,
        _hasUtf8Text = hasUtf8Text,
        _isRawTable = isRawTable;

  /// App-defined named custom event (`nv.custom` + `CUSTOM_NAMED`).
  ///
  /// When dispatching, [data] (if provided) is sent verbatim; otherwise [value] (when non-null) is
  /// encoded as `NvBinValue`. When drained, [data] holds the raw bytes and [value] holds the
  /// decoded Dart object (or `null` when [data] is empty or not valid `NvBinValue`).
  const RuntimeEvent.custom(
    int nodeId,
    String name, {
    Object? value,
    Uint8List? data,
    int flags = 0,
    int surfaceId = 0,
    int timestampUs = 0,
    Key64? timestamp,
  }) : this(
          table: nvTableCustom,
          event: 0,
          surfaceId: surfaceId,
          nodeId: nodeId,
          timestampUs: timestampUs,
          timestamp: timestamp,
          flags: ((flags & ~_internalFramingMask) | nvEventFlagCustomNamed) & 0xFFFFFFFF,
          name: name,
          data: data,
          value: value,
        );

  const RuntimeEvent.press(int nodeId, double x, double y, {int surfaceId = 0, int timestampUs = 0, Key64? timestamp})
      : this(
          table: nvTableInteraction,
          event: 0, // NvInteractionEvent.press
          surfaceId: surfaceId,
          nodeId: nodeId,
          x: x,
          y: y,
          timestampUs: timestampUs,
          timestamp: timestamp,
        );

  const RuntimeEvent.contextMenu(int nodeId, double x, double y, {int surfaceId = 0, int timestampUs = 0, Key64? timestamp})
      : this(
          table: nvTableInteraction,
          event: 1, // NvInteractionEvent.contextMenu
          surfaceId: surfaceId,
          nodeId: nodeId,
          x: x,
          y: y,
          timestampUs: timestampUs,
          timestamp: timestamp,
        );

  const RuntimeEvent.focus(int nodeId, {bool focused = true, int surfaceId = 0, int timestampUs = 0, Key64? timestamp})
      : this(
          table: nvTableInteraction,
          event: focused ? 2 : 3, // NvInteractionEvent.focus / blur
          surfaceId: surfaceId,
          nodeId: nodeId,
          timestampUs: timestampUs,
          timestamp: timestamp,
        );

  /// Pointer down / move / up / enter / leave / cancel; [button] is `0..=7` (bits 8..=10 of
  /// `flags`), [pointerButtons] is the pressed-button bitmask (`payload[3]` low 16 bits),
  /// [pointerType] is `0 = mouse`, `1 = pen`, `2 = touch` (`payload[3]` bits 16..=23), [isPrimary]
  /// is W3C `isPrimary` (bit 24) and [pointerExt] the optional pen / touch record.
  RuntimeEvent.pointer(
    NvInteractionEvent kind,
    int nodeId,
    double x,
    double y, {
    int pointerId = 0,
    int button = 0,
    int pointerButtons = 0,
    int pointerType = 0,
    bool isPrimary = false,
    PointerExt? pointerExt,
    int modifiers = 0,
    bool capture = false,
    int surfaceId = 0,
    int timestampUs = 0,
    Key64? timestamp,
  }) : this(
          table: nvTableInteraction,
          event: kind.code,
          surfaceId: surfaceId,
          nodeId: nodeId,
          x: x,
          y: y,
          pointerId: pointerId,
          pointerButtons: pointerButtons & 0xFFFF,
          pointerType: pointerType & 0xFF,
          isPrimary: isPrimary,
          pointerExt: pointerExt,
          flags: (modifiers & _modMask) |
              (((button & 7) << nvEventFlagButtonShift) & nvEventFlagButtonMask) |
              (capture ? nvEventFlagCapture : 0),
          timestampUs: timestampUs,
          timestamp: timestamp,
        );

  /// An untargeted OS pointer sample (`RAW_POINTER`, `push_pointer_raw(_ext)`) the core resolves
  /// against the laid-out scene: hit test, W3C capture, `isPrimary`, `:hover` / `:active`.
  /// [kind] is `pointerDown` / `pointerMove` / `pointerUp` / `pointerLeave` / `pointerCancel`
  /// (a cancel with `pointerId: nvPointerIdAll` cancels every pointer).
  RuntimeEvent.pointerRaw(
    NvInteractionEvent kind,
    double x,
    double y, {
    int pointerId = 0,
    int button = 0,
    int pointerButtons = 0,
    int pointerType = 0,
    PointerExt? pointerExt,
    int modifiers = 0,
    int surfaceId = 0,
    int timestampUs = 0,
    Key64? timestamp,
  }) : this(
          table: nvTableInteraction,
          event: kind.code,
          surfaceId: surfaceId,
          x: x,
          y: y,
          pointerId: pointerId,
          pointerButtons: pointerButtons & 0xFFFF,
          pointerType: pointerType & 0xFF,
          pointerExt: pointerExt,
          flags: (modifiers & _modMask) |
              (((button & 7) << nvEventFlagButtonShift) & nvEventFlagButtonMask) |
              nvEventFlagRawPointer,
          timestampUs: timestampUs,
          timestamp: timestamp,
        );

  /// A press-drag-release scrub sample (`SCRUB`, Rust `push_pointer_scrub`) of the contact that
  /// opened a menu: `pointerDown` starts where it rests, `pointerMove` highlights, `pointerUp`
  /// activates, `pointerCancel` ends. The host-tested target is [nodeId], or the host-owned row
  /// [hostRow] (nonzero token) when [nodeId] is 0; both 0: over nothing.
  RuntimeEvent.pointerScrub(
    NvInteractionEvent kind,
    double x,
    double y, {
    required int pointerId,
    required int pointerType,
    int nodeId = 0,
    int hostRow = 0,
    int surfaceId = 0,
    int timestampUs = 0,
  }) : this(
          table: nvTableInteraction,
          event: kind.code,
          surfaceId: surfaceId,
          nodeId: nodeId,
          x: x,
          y: y,
          pointerId: pointerId,
          pointerType: pointerType & 0xFF,
          isPrimary: true,
          flags: nvEventFlagScrub,
          timestampUs: timestampUs,
          p4: nodeId == 0 ? hostRow : 0,
        );

  /// An untargeted OS trackpad sample (`RAW_POINTER`, Rust `try_push_trackpad_raw`) the core hit-tests
  /// at its focal point: [kind] is `magnify` ([delta] = scale multiplier, `> 0`, `1` = no change) or
  /// `rotate` ([delta] = clockwise radians); only [modifiers] are kept. `null` for a sample ingress
  /// would reject (non-finite values, a non-positive scale, another kind).
  static RuntimeEvent? trackpadRaw(
    NvInteractionEvent kind,
    double x,
    double y,
    double delta,
    NvTrackpadPhase phase, {
    int modifiers = 0,
    int surfaceId = 0,
    int timestampUs = 0,
    Key64? timestamp,
  }) {
    // Checked after rounding to `f32`, the width ingress sees (`1e39` is infinite there, `1e-50` zero).
    final f = Float32List.fromList([x, y, delta]);
    final magnify = kind == NvInteractionEvent.magnify;
    if ((!magnify && kind != NvInteractionEvent.rotate) ||
        !f[0].isFinite ||
        !f[1].isFinite ||
        !f[2].isFinite ||
        (magnify && !(f[2] > 0))) {
      return null;
    }
    return RuntimeEvent(
      table: nvTableInteraction,
      event: kind.code,
      surfaceId: surfaceId,
      x: x,
      y: y,
      delta: delta,
      trackpadPhase: phase,
      flags: (modifiers & _modMask) | nvEventFlagRawPointer,
      timestampUs: timestampUs,
      timestamp: timestamp,
    );
  }

  /// [trackpadRaw] of a pinch sample ([scale]: multiplier, `> 0`).
  static RuntimeEvent? magnifyRaw(double x, double y, double scale, NvTrackpadPhase phase,
          {int modifiers = 0, int surfaceId = 0, int timestampUs = 0, Key64? timestamp}) =>
      trackpadRaw(NvInteractionEvent.magnify, x, y, scale, phase,
          modifiers: modifiers, surfaceId: surfaceId, timestampUs: timestampUs, timestamp: timestamp);

  /// [trackpadRaw] of a rotation sample ([radians]: clockwise).
  static RuntimeEvent? rotateRaw(double x, double y, double radians, NvTrackpadPhase phase,
          {int modifiers = 0, int surfaceId = 0, int timestampUs = 0, Key64? timestamp}) =>
      trackpadRaw(NvInteractionEvent.rotate, x, y, radians, phase,
          modifiers: modifiers, surfaceId: surfaceId, timestampUs: timestampUs, timestamp: timestamp);

  const RuntimeEvent.wheel(
    int nodeId,
    double dx,
    double dy, {
    int modifiers = 0,
    int surfaceId = 0,
    int timestampUs = 0,
    Key64? timestamp,
  }) : this(
          table: nvTableInteraction,
          event: 11, // NvInteractionEvent.wheel
          surfaceId: surfaceId,
          nodeId: nodeId,
          x: dx,
          y: dy,
          flags: modifiers & _modMask,
          timestampUs: timestampUs,
          timestamp: timestamp,
        );

  /// Zero-copy clipboard paste event (`nv.interaction` / `NvInteractionEvent.paste`); serialized
  /// straight into the event arena during [EventBatch.encode] / [EventBatch.encodeInto].
  const RuntimeEvent.paste(
    int nodeId, {String? text, String? html, List<PasteFile>? files, bool truncated = false, int modifiers = 0, int surfaceId = 0, int timestampUs = 0, Key64? timestamp}
  ) : this(
        table: nvTableInteraction, event: 17, surfaceId: surfaceId, nodeId: nodeId,
        flags: modifiers & _modMask, pasteText: text, pasteHtml: html, pasteFiles: files,
        pasteTruncated: truncated, timestampUs: timestampUs, timestamp: timestamp,
      );

  /// Viewport visibility transition report (`nv.layout` / `NvLayoutEvent.visibility`).
  factory RuntimeEvent.visibility(
    int nodeId, {required bool visible, double ratio = 0, double width = 0, double height = 0, bool initial = false, int surfaceId = 0, int timestampUs = 0, Key64? timestamp}
  ) => RuntimeEvent.table(
        nvTableLayout, NvLayoutEvent.visibility.code, surfaceId: surfaceId, nodeId: nodeId,
        payload: <int>[
          (visible ? nvVisibilityFlagVisible : 0) | (initial ? nvVisibilityFlagInitial : 0),
          f32ToBits(ratio.isFinite ? ratio.clamp(0.0, 1.0).toDouble() : 0.0),
          f32ToBits(width.isFinite && width > 0 ? width : 0.0),
          f32ToBits(height.isFinite && height > 0 ? height : 0.0), 0, 0,
        ], timestampUs: timestampUs, timestamp: timestamp);

  /// `keyDown` / `keyUp`: [key] is the W3C key value (`<= 16 B` UTF-8 packed inline in `payload[2..6]`,
  /// longer keys split in the byte arena), [code] is the physical key code.
  RuntimeEvent.key(
    NvInteractionEvent kind,
    int nodeId,
    String key,
    String code, {
    int modifiers = 0,
    int keyCode = 0,
    bool composing = false, bool inTextInput = false, bool inInteractiveControl = false,
    int surfaceId = 0,
    int timestampUs = 0,
    Key64? timestamp,
  }) : this(
          table: nvTableInteraction,
          event: kind.code,
          surfaceId: surfaceId,
          nodeId: nodeId,
          key: key,
          code: code,
          keyCode: keyCode,
          flags: (modifiers & _modMask) | (composing ? nvEventFlagComposing : 0) | (inTextInput ? nvEventFlagInTextInput : 0) | (inInteractiveControl ? nvEventFlagInInteractiveControl : 0),
          timestampUs: timestampUs,
          timestamp: timestamp,
        );

  /// Scroll position report ([x], [y] = offset; [contentWidth] / [contentHeight] = extent).
  RuntimeEvent.scroll(
    int nodeId,
    double x,
    double y,
    double contentWidth,
    double contentHeight, {
    int surfaceId = 0,
    int timestampUs = 0,
    Key64? timestamp,
  }) : this(
          table: nvTableScroll,
          event: NvScrollEvent.scroll.code,
          surfaceId: surfaceId,
          nodeId: nodeId,
          x: x,
          y: y,
          width: contentWidth,
          height: contentHeight,
          timestampUs: timestampUs,
          timestamp: timestamp,
        );

  /// Scroll container settled onto a scroll-snap target ([x], [y] = offset; [contentWidth] / [contentHeight] = extent).
  RuntimeEvent.scrollSnap(
    int nodeId,
    double x,
    double y,
    double contentWidth,
    double contentHeight, {
    int itemIndexPlusOne = 0,
    int surfaceId = 0,
    int timestampUs = 0,
    Key64? timestamp,
  }) : this(
          table: nvTableScroll,
          event: NvScrollEvent.snap.code,
          surfaceId: surfaceId,
          nodeId: nodeId,
          x: x,
          y: y,
          width: contentWidth,
          height: contentHeight,
          p4: itemIndexPlusOne & 0xFFFFFFFF,
          timestampUs: timestampUs,
          timestamp: timestamp,
        );

  /// Speculative content rect ([x], [y], [width], [height]) to pre-mount around the viewport.
  RuntimeEvent.scrollPrepare(
    int nodeId,
    double x,
    double y,
    double width,
    double height, {
    int surfaceId = 0,
    int timestampUs = 0,
    Key64? timestamp,
  }) : this(
          table: nvTableScroll,
          event: NvScrollEvent.prepare.code,
          surfaceId: surfaceId,
          nodeId: nodeId,
          x: x,
          y: y,
          width: width,
          height: height,
          timestampUs: timestampUs,
          timestamp: timestamp,
        );

  const RuntimeEvent.layout(
    int nodeId, double x, double y, double width, double height, {int surfaceId = 0, int timestampUs = 0, Key64? timestamp}
  ) : this(table: nvTableLayout, event: 0, surfaceId: surfaceId, nodeId: nodeId, x: x, y: y, width: width, height: height, timestampUs: timestampUs, timestamp: timestamp);

  const RuntimeEvent.resize(
    int nodeId, double width, double height, {int surfaceId = 0, int timestampUs = 0, Key64? timestamp}
  ) : this(table: nvTableLayout, event: 1, surfaceId: surfaceId, nodeId: nodeId, x: 0.0, y: 0.0, width: width, height: height, timestampUs: timestampUs, timestamp: timestamp);

  /// Generic table event for any module-defined `EventEnum` with optional raw binary [data].
  const RuntimeEvent.table(
    Key64 table,
    int event, {
    int surfaceId = 0,
    int nodeId = 0,
    int flags = 0,
    List<int>? payload,
    Uint8List? data,
    int timestampUs = 0,
    Key64? timestamp,
  }) : this(
          table: table,
          event: event,
          surfaceId: surfaceId,
          nodeId: nodeId,
          flags: (flags & ~_internalFramingMask) & 0xFFFFFFFF,
          rawPayload: payload,
          data: data,
          timestampUs: timestampUs,
          timestamp: timestamp,
          isRawTable: true,
        );

  /// Generic table event for any module-defined `EventEnum` with validated UTF-8 [text]
  /// (`UTF8_BYTES` set, 6 optional inline payload words, internal framing bits stripped).
  const RuntimeEvent.tableText(
    Key64 table,
    int event,
    String text, {
    int surfaceId = 0,
    int nodeId = 0,
    int flags = 0,
    List<int>? payload,
    int timestampUs = 0,
    Key64? timestamp,
  }) : this(
          table: table,
          event: event,
          surfaceId: surfaceId,
          nodeId: nodeId,
          flags: ((flags & ~_internalFramingMask) | nvEventFlagUtf8Bytes) & 0xFFFFFFFF,
          text: text,
          rawPayload: payload,
          timestampUs: timestampUs,
          timestamp: timestamp,
          hasUtf8Text: true,
          isRawTable: true,
        );

  final Key64 table;
  final int event;
  final int surfaceId;
  final int nodeId;
  final int timestampUs;
  final Key64? _timestamp;
  final bool _hasUtf8Text;
  final bool _isRawTable;
  final int flags;
  final double x, y, width, height;
  final int pointerId;
  final int pointerButtons;
  final int pointerType;
  /// W3C `isPrimary` (`payload[3]` bit 24).
  final bool isPrimary;
  /// Pen / touch properties (`POINTER_EXT`), when present.
  final PointerExt? pointerExt;
  /// `magnify`: scale multiplier (`> 0`); `rotate`: clockwise radians (`payload[2]`).
  final double delta;
  /// The OS gesture phase of a `magnify` / `rotate` sample (`payload[3]`).
  final NvTrackpadPhase? trackpadPhase;
  final int keyCode;
  final String key;
  final String code;
  final String text;
  final String name;
  final Uint8List? data;
  final Object? value;
  final String? pasteText;
  final String? pasteHtml;
  final List<PasteFile>? pasteFiles;
  final bool pasteTruncated;
  final List<int>? _rawPayload;
  final int payload0, payload1, payload2, payload3, payload4, payload5;
  final bool _hasFlatPayload;

  /// Raw 6-word payload (`p0..p5`); materialized lazily for decoded events to avoid per-event list
  /// allocations on the hot path.
  List<int>? get rawPayload => _rawPayload ??
      (_hasFlatPayload
          ? List<int>.unmodifiable(<int>[payload0, payload1, payload2, payload3, payload4, payload5])
          : null);

  /// Whether this event carries validated UTF-8 text bytes (`NV_EVENT_FLAG_UTF8_BYTES`).
  bool get hasUtf8Text => _hasUtf8Text;

  /// Whether this event was constructed via [RuntimeEvent.table] or [RuntimeEvent.tableText] and
  /// encodes `rawPayload[0..6]` + text/bytes verbatim even for built-in table keys.
  bool get isRawTable => _isRawTable;

  /// Exact 64-bit timestamp in microseconds (safe above 2^53 on Dart-web).
  Key64 get timestamp => _timestamp ?? Key64.fromInt(timestampUs);

  NvInteractionEvent? get interaction => table == nvTableInteraction ? NvInteractionEvent.fromCode(event) : null;
  NvScrollEvent? get scrollEvent => table == nvTableScroll ? NvScrollEvent.fromCode(event) : null;
  /// 0-based snapped item index carried on `ScrollEvent::Snap` (`null` when absent).
  int? get scrollSnapIndex => scrollEvent == NvScrollEvent.snap && payload4 > 0 ? payload4 - 1 : null;
  NvLayoutEvent? get layoutEvent => table == nvTableLayout ? NvLayoutEvent.fromCode(event) : null;
  bool get isCustom => table == nvTableCustom && (flags & nvEventFlagCustomNamed) != 0;

  int get modifiers => flags & _modMask;
  int get pointerButton => (flags & nvEventFlagButtonMask) >>> nvEventFlagButtonShift;
  bool get isCapture => (flags & nvEventFlagCapture) != 0;
  bool get isComposing => (flags & nvEventFlagComposing) != 0;
  bool get bubbles => (flags & nvEventFlagNoBubble) == 0;
  bool get isRawPointer => (flags & nvEventFlagRawPointer) != 0;

  /// A press-drag-release scrub sample ([RuntimeEvent.pointerScrub]).
  bool get isScrub => (flags & nvEventFlagScrub) != 0;
}

/// The `NvPointerExt` record (pressure in `[0, 1]`, tangential pressure in `[-1, 1]`, tilt in
/// degrees `[-90, 90]`, twist in `[0, 359]`, contact size in logical px). Coalesced samples are not
/// carried from Dart. Out-of-range values are clamped when encoded.
final class PointerExt {
  const PointerExt({
    this.pressure = 0,
    this.tangentialPressure = 0,
    this.tiltX = 0,
    this.tiltY = 0,
    this.twist = 0,
    this.width = 0,
    this.height = 0,
  });

  final double pressure, tangentialPressure, tiltX, tiltY, twist, width, height;

  static double _fit(double v, double lo, double hi) => v.isFinite ? v.clamp(lo, hi).toDouble() : 0;

  /// Writes the record's `nvPointerExtSize` little-endian bytes (`coalesced_count = 0`) into [dst]
  /// at [offset] without allocating a temporary `Uint8List`.
  void writeInto(Uint8List dst, int offset) {
    ByteData.sublistView(dst, offset, offset + nvPointerExtSize)
      ..setFloat32(0, _fit(pressure, 0, 1), Endian.little)
      ..setFloat32(4, _fit(tangentialPressure, -1, 1), Endian.little)
      ..setFloat32(8, _fit(tiltX, -90, 90), Endian.little)
      ..setFloat32(12, _fit(tiltY, -90, 90), Endian.little)
      ..setFloat32(16, _fit(twist, 0, 359), Endian.little)
      ..setFloat32(20, _fit(width, 0, double.maxFinite), Endian.little)
      ..setFloat32(24, _fit(height, 0, double.maxFinite), Endian.little)
      ..setUint32(28, 0, Endian.little);
  }

  /// The record's `nvPointerExtSize` little-endian bytes (`coalesced_count = 0`).
  Uint8List toBytes() {
    final out = Uint8List(nvPointerExtSize);
    writeInto(out, 0);
    return out;
  }

  /// Decodes the record at the start of [bytes] (`null` when too short).
  static PointerExt? fromBytes(Uint8List bytes) {
    if (bytes.length < nvPointerExtSize) {
      return null;
    }
    final v = ByteData.sublistView(bytes);
    double f(int o) => v.getFloat32(o, Endian.little);
    return PointerExt(
      pressure: f(0), tangentialPressure: f(4), tiltX: f(8), tiltY: f(12), twist: f(16), width: f(20), height: f(24));
  }

  @override
  bool operator ==(Object other) =>
      other is PointerExt &&
      other.pressure == pressure &&
      other.tangentialPressure == tangentialPressure &&
      other.tiltX == tiltX &&
      other.tiltY == tiltY &&
      other.twist == twist &&
      other.width == width &&
      other.height == height;

  @override
  int get hashCode => Object.hash(pressure, tangentialPressure, tiltX, tiltY, twist, width, height);
}
