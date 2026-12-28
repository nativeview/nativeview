/// Flutter `EditableText` caret/selection bounding-rect measurement and synchronous
/// `KeyDown::prevent_default` interception helpers for `NvTextInputFlutterOverlay`.
library;

import 'package:flutter/foundation.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_text_input_dart/nativeview_text_input_dart.dart';

/// Dispatches hardware [event] on a focused text overlay ONCE ahead of `EditableText` and parent
/// `NvCanvasView` default handling:
/// - `Tab` (without Ctrl/Alt/Meta): respects IME composition and `prevent_default()` before running
///   surface focus traversal.
/// - `Escape` / `GoBack`: respects IME composition before running `forwardCloseKey`.
/// - All other mapped keys: returns [KeyEventResult.handled] iff `down && !composing && prevented`,
///   else [KeyEventResult.ignored] so Flutter's ancestor `DefaultTextEditingShortcuts` (undo, copy,
///   select-all) still run while `NvCanvasView._onKey` skips them via `_focus.hasPrimaryFocus`.
KeyEventResult handleOverlayKeyEvent(
  NvCanvasController controller,
  int nodeId,
  KeyEvent event,
  bool composing,
) {
  final down = event is! KeyUpEvent;
  if (event.logicalKey == LogicalKeyboardKey.tab) {
    final kb = HardwareKeyboard.instance;
    if (!kb.isControlPressed && !kb.isAltPressed && !kb.isMetaPressed) {
      final mods = (kb.isShiftPressed ? nvEventFlagModShift : 0) |
          (event is KeyRepeatEvent ? nvEventFlagModRepeat : 0);
      final disp = controller.forwardKeyDisposition(
        'Tab', 'Tab', down: down, modifiers: mods, composing: composing, nodeId: nodeId,
      );
      if (composing) return KeyEventResult.skipRemainingHandlers;
      if (!down) return KeyEventResult.skipRemainingHandlers;
      if (controller.isKeyDefaultPrevented(disp)) return KeyEventResult.handled;
      final handled = controller.traverseFocus(
        reverse: kb.isShiftPressed,
        flags: nvFocusTraverseNoWrap | nvFocusTraverseScrollIntoView,
      );
      return handled ? KeyEventResult.handled : KeyEventResult.skipRemainingHandlers;
    }
  }
  if (event.logicalKey == LogicalKeyboardKey.escape || event.logicalKey == LogicalKeyboardKey.goBack) {
    final isEsc = event.logicalKey == LogicalKeyboardKey.escape;
    final key = isEsc ? closeKeyEscape : closeKeyGoBack;
    final code = isEsc ? 'Escape' : 'BrowserBack';
    if (composing) {
      final mods = nvHardwareModifiers() | (event is KeyRepeatEvent ? nvEventFlagModRepeat : 0);
      controller.forwardKeyDisposition(key, code, down: down, modifiers: mods, composing: true, nodeId: nodeId);
      return KeyEventResult.skipRemainingHandlers;
    }
    final consumed = controller.forwardCloseKey(key, code: code, down: down, repeat: event is KeyRepeatEvent);
    return consumed ? KeyEventResult.handled : KeyEventResult.skipRemainingHandlers;
  }
  if (event is KeyDownEvent && !composing) {
    final kb = HardwareKeyboard.instance;
    final primaryPasteMod = defaultTargetPlatform == TargetPlatform.macOS
        ? (kb.isMetaPressed && !kb.isControlPressed)
        : (kb.isControlPressed && !kb.isMetaPressed);
    if (event.logicalKey == LogicalKeyboardKey.paste ||
        (event.logicalKey == LogicalKeyboardKey.keyV && primaryPasteMod && !kb.isAltPressed)) {
      // Handled once by ancestor `NvCanvasView._onKey` (KeyDown + Paste shortcut order).
      return KeyEventResult.ignored;
    }
  }
  final mapped = nvKeyFromFlutterEvent(event);
  if (mapped == null) return KeyEventResult.ignored;
  final disp = controller.forwardKeyDisposition(
    mapped.key, mapped.code, down: down, modifiers: mapped.modifiers, composing: composing, nodeId: nodeId,
  );
  if (down && !composing && controller.isKeyDefaultPrevented(disp)) return KeyEventResult.handled;
  return KeyEventResult.ignored;
}

/// Pre-dedup live-rect input cache so unchanged commits skip `getBoxesForSelection` & rect allocs,
/// while scroll offset, typography, spans, direction, or masking changes immediately invalidate.
final class NvLiveRectInputCache {
  bool _valid = false;
  String _text = '';
  TextSelection _sel = const TextSelection.collapsed(offset: -1);
  bool _composing = false;
  Rect _field = Rect.zero;
  EdgeInsets _pad = EdgeInsets.zero;
  double _scrollOffset = 0.0;
  Object? _style;
  Object? _spans;
  bool _secure = false;
  int _inputKind = 0;
  bool _multiline = false;
  bool _rtl = false;

  bool unchanged({
    required String text,
    required TextSelection sel,
    required bool composing,
    required Rect field,
    required EdgeInsets pad,
    required double scrollOffset,
    required Object? style,
    required Object? spans,
    required bool secure,
    required int inputKind,
    required bool multiline,
    required bool rtl,
  }) =>
      _valid &&
      identical(_text, text) &&
      _sel == sel &&
      _composing == composing &&
      _field == field &&
      _pad == pad &&
      _scrollOffset == scrollOffset &&
      _style == style &&
      identical(_spans, spans) &&
      _secure == secure &&
      _inputKind == inputKind &&
      _multiline == multiline &&
      _rtl == rtl;

  void record({
    required String text,
    required TextSelection sel,
    required bool composing,
    required Rect field,
    required EdgeInsets pad,
    required double scrollOffset,
    required Object? style,
    required Object? spans,
    required bool secure,
    required int inputKind,
    required bool multiline,
    required bool rtl,
  }) {
    _valid = true;
    _text = text;
    _sel = sel;
    _composing = composing;
    _field = field;
    _pad = pad;
    _scrollOffset = scrollOffset;
    _style = style;
    _spans = spans;
    _secure = secure;
    _inputKind = inputKind;
    _multiline = multiline;
    _rtl = rtl;
  }

  void invalidate() => _valid = false;
}

/// Measures caret or multi-line selection bounds on [editableKey]'s `RenderEditable` into
/// surface logical coordinates relative to [fieldRect] (with [innerPadding]).
/// Returns `null` before `RenderEditable` has laid out so explicit queries are retried cleanly.
NvTextSelectionRect? measureEditableSelectionRect({
  required GlobalKey<EditableTextState> editableKey,
  required Rect fieldRect,
  required EdgeInsets innerPadding,
  required String text,
  required TextSelection liveSelection,
  required int queryStart,
  required int queryEnd,
  required bool composing,
  required int queryGen,
}) {
  final RenderEditable? render = editableKey.currentState?.renderEditable;
  if (render == null || !render.hasSize) return null;
  final int len = text.length;
  final int lo16;
  final int hi16;
  if (NvTextSelectionRect.isLiveQuery(queryStart, queryGen)) {
    final s0 = liveSelection.isValid ? liveSelection.start.clamp(0, len) : len;
    final s1 = liveSelection.isValid ? liveSelection.end.clamp(0, len) : len;
    lo16 = s0 <= s1 ? s0 : s1;
    hi16 = s0 <= s1 ? s1 : s0;
  } else {
    final a = utf8ByteToUtf16Offset(text, queryStart).clamp(0, len);
    final b = utf8ByteToUtf16Offset(text, queryEnd).clamp(0, len);
    lo16 = a <= b ? a : b;
    hi16 = a <= b ? b : a;
  }
  final bool isRange = lo16 < hi16;
  final ox = fieldRect.left + innerPadding.left;
  final oy = fieldRect.top + innerPadding.top;
  final bool rtl = render.textDirection == TextDirection.rtl;

  Rect local;
  if (isRange) {
    final boxes = render.getBoxesForSelection(TextSelection(baseOffset: lo16, extentOffset: hi16));
    if (boxes.isNotEmpty) {
      var minX = double.infinity, minY = double.infinity;
      var maxX = double.negativeInfinity, maxY = double.negativeInfinity;
      for (final b in boxes) {
        if (b.left < minX) minX = b.left;
        if (b.top < minY) minY = b.top;
        if (b.right > maxX) maxX = b.right;
        if (b.bottom > maxY) maxY = b.bottom;
      }
      local = Rect.fromLTRB(minX, minY, maxX, maxY);
    } else {
      local = render.getLocalRectForCaret(TextPosition(offset: hi16));
    }
  } else {
    local = render.getLocalRectForCaret(TextPosition(offset: hi16));
  }
  return finalizeTextInputSelectionRect(
    rx: ox + local.left,
    ry: oy + local.top,
    rw: local.width,
    rh: local.height,
    fx: fieldRect.left,
    fy: fieldRect.top,
    fw: fieldRect.width,
    fh: fieldRect.height,
    isRange: isRange,
    rtl: rtl,
    composing: composing,
    queryGen: queryGen,
  );
}
