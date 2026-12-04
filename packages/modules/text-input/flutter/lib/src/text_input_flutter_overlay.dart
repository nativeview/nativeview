/// Pluggable interactive Flutter [NveTableOverlay] for `nve.text_input` ([TextInputTable]):
/// mounts a live [EditableText] with controlled-text sync ([NveControlledText] +
/// `SceneFact::ValueGeneration`), IME composition events, grapheme-safe `maxLength` clamping,
/// autofill hints, secure masking, submit, and focus/blur routing via `RuntimeEvent.tableText`.
library;

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:nve_flutter/nve_flutter.dart' hide NveAutofillHint, NveInputKind, NveInputMode, TextInputTable;
import 'package:nve_text_input_dart/nve_text_input_dart.dart';

import 'text_input_flutter_hints.dart';

/// Frame-independent snapshot of one live `nve.text_input` node captured by
/// [NveTextInputFlutterOverlay].
final class NveTextInputOverlaySnapshot extends NveOverlayNodeSnapshot {
  const NveTextInputOverlaySnapshot({
    required super.nodeId,
    required super.rect,
    required super.textStyle,
    required super.visible,
    required super.disabled,
    required super.zOrder,
    super.clipRect,
    required this.value,
    required this.placeholder,
    required this.secure,
    required this.multiline,
    required this.readOnly,
    required this.inputKind,
    required this.inputMode,
    required this.autofill,
    required this.maxLength,
    required this.valueGen,
    required this.listeners,
    required this.innerPadding,
  });

  final String value;
  final String placeholder;
  final bool secure;
  final bool multiline;
  final bool readOnly;
  final int inputKind;
  final int inputMode;
  final int? autofill;
  final int maxLength;
  final int valueGen;
  final int listeners;
  final EdgeInsets innerPadding;

  @override
  bool operator ==(Object other) =>
      other is NveTextInputOverlaySnapshot &&
      other.nodeId == nodeId &&
      other.rect == rect &&
      other.textStyle == textStyle &&
      other.visible == visible &&
      other.disabled == disabled &&
      other.zOrder == zOrder &&
      other.clipRect == clipRect &&
      other.value == value &&
      other.placeholder == placeholder &&
      other.secure == secure &&
      other.multiline == multiline &&
      other.readOnly == readOnly &&
      other.inputKind == inputKind &&
      other.inputMode == inputMode &&
      other.autofill == autofill &&
      other.maxLength == maxLength &&
      other.valueGen == valueGen &&
      other.listeners == listeners &&
      other.innerPadding == innerPadding;

  @override
  int get hashCode => Object.hash(
        nodeId,
        rect,
        textStyle,
        visible,
        disabled,
        zOrder,
        clipRect,
        value,
        placeholder,
        secure,
        multiline,
        readOnly,
        inputKind,
        inputMode,
        autofill,
        maxLength,
        valueGen,
        listeners,
        innerPadding,
      );
}

/// Interactive Flutter widget overlay for `nve.text_input`, mounted via [NveCanvasView.overlays].
final class NveTextInputFlutterOverlay extends NveTableOverlay<NveTextInputOverlaySnapshot> {
  const NveTextInputFlutterOverlay();

  @override
  Key64 get tableKey => TextInputTable.key;

  @override
  NveTextInputOverlaySnapshot? capture(
    NveSceneTree tree,
    TableReader table,
    int row,
    int index,
    Rect visualRect,
    NveTextStyle textStyle, {
    required bool visible,
    required bool disabled,
    required int zOrder,
    Rect? clipRect,
  }) {
    final s = tree.s;
    return NveTextInputOverlaySnapshot(
      nodeId: s.nodeId(index),
      rect: visualRect,
      textStyle: textStyle,
      visible: visible,
      disabled: disabled,
      zOrder: zOrder,
      clipRect: clipRect,
      value: s.str(table, row, TextInputTable.value),
      placeholder: s.str(table, row, TextInputTable.placeholder),
      secure: table.boolean(row, TextInputTable.secure),
      multiline: table.boolean(row, TextInputTable.multiline),
      readOnly: table.boolean(row, TextInputTable.readOnly),
      inputKind: table.enumValue(row, TextInputTable.inputKind),
      inputMode: table.enumValue(row, TextInputTable.inputMode),
      autofill: table.optEnumValue(row, TextInputTable.autofill),
      maxLength: table.optU32(row, TextInputTable.maxLength) ?? 0,
      valueGen: s.facts.valueGenerationAt(index),
      listeners: table.eventMask(row, TextInputTable.eventsWord),
      innerPadding: NveTextInputFlutterHints.innerPadding(tree, index, visualRect, textStyle.fontSize),
    );
  }

  @override
  Widget buildOverlay(BuildContext context, NveCanvasController controller, NveTextInputOverlaySnapshot snapshot) =>
      _NveTextInputOverlayWidget(controller: controller, snapshot: snapshot);
}

class _NveTextInputOverlayWidget extends StatefulWidget {
  const _NveTextInputOverlayWidget({required this.controller, required this.snapshot});

  final NveCanvasController controller;
  final NveTextInputOverlaySnapshot snapshot;

  @override
  State<_NveTextInputOverlayWidget> createState() => _NveTextInputOverlayWidgetState();
}

class _NveTextInputOverlayWidgetState extends State<_NveTextInputOverlayWidget> {
  late final TextEditingController _textController;
  late final FocusNode _focusNode;
  final NveControlledText _controlled = NveControlledText();
  bool _wasFocused = false;
  bool _wasComposing = false;
  String _lastComposingText = '';

  @override
  void initState() {
    super.initState();
    final snap = widget.snapshot;
    _textController = TextEditingController(text: snap.value);
    _controlled.appPublished(snap.value, snap.value, valueGen: snap.valueGen);
    _textController.addListener(_onEditingValueChanged);
    _focusNode = FocusNode(debugLabel: 'NveTextInput(${snap.nodeId})')..addListener(_onFocusChanged);
  }

  @override
  void didUpdateWidget(covariant _NveTextInputOverlayWidget oldWidget) {
    super.didUpdateWidget(oldWidget);
    final snap = widget.snapshot;
    final val = _textController.value;
    final composing = val.composing.isValid && !val.composing.isCollapsed;
    if (composing) {
      _controlled.deferAppValue(snap.value, valueGen: snap.valueGen);
    } else if (_controlled.appPublished(snap.value, val.text, valueGen: snap.valueGen)) {
      _applyHostText(snap.value);
    }
  }

  @override
  void dispose() {
    if (_wasFocused && !widget.controller.isDisposed) {
      _wasFocused = false;
      widget.controller.reportFocus(widget.snapshot.nodeId, focused: false);
    }
    _textController
      ..removeListener(_onEditingValueChanged)
      ..dispose();
    _focusNode
      ..removeListener(_onFocusChanged)
      ..dispose();
    super.dispose();
  }

  void _applyHostText(String value) {
    _controlled.withHostWrite(() {
      final sel = _textController.selection;
      final start = sel.start.clamp(0, value.length);
      final end = sel.end.clamp(0, value.length);
      _textController.value = TextEditingValue(
        text: value,
        selection: sel.isValid ? TextSelection(baseOffset: start, extentOffset: end) : TextSelection.collapsed(offset: value.length),
      );
    });
  }

  void _emitTableText(int eventId, String text) {
    widget.controller.dispatch(<RuntimeEvent>[
      RuntimeEvent.tableText(
        TextInputTable.key,
        eventId,
        text,
        nodeId: widget.snapshot.nodeId,
        timestampUs: DateTime.now().microsecondsSinceEpoch,
      ),
    ]);
  }

  void _emitCompositionIfSubscribed(int eventId, String text) {
    final bit = textInputEventBit(eventId);
    if (bit != 0 && (widget.snapshot.listeners & bit) != 0) {
      _emitTableText(eventId, NveTextInputFlutterHints.wellFormedUtf16(text));
    }
  }

  void _onEditingValueChanged() {
    if (_controlled.writing) return;
    _reconcileEditingValue(_textController.value, forceEndComposition: false);
  }

  String _reconcileEditingValue(TextEditingValue incoming, {required bool forceEndComposition}) {
    final snap = widget.snapshot;
    final hasComp = !forceEndComposition && incoming.composing.isValid && !incoming.composing.isCollapsed;
    if (hasComp) {
      final start = incoming.composing.start.clamp(0, incoming.text.length);
      final end = incoming.composing.end.clamp(start, incoming.text.length);
      final slice = incoming.text.substring(start, end);
      if (!_wasComposing) {
        _wasComposing = true;
        _lastComposingText = slice;
        _emitCompositionIfSubscribed(TextInputTable.eventCompositionStart, slice);
      } else if (slice != _lastComposingText) {
        _lastComposingText = slice;
        _emitCompositionIfSubscribed(TextInputTable.eventCompositionUpdate, slice);
      }
      return incoming.text;
    }

    if (_wasComposing) {
      _wasComposing = false;
      final ended = _lastComposingText;
      _lastComposingText = '';
      _emitCompositionIfSubscribed(TextInputTable.eventCompositionEnd, ended);
    }

    final repaired = NveTextInputFlutterHints.wellFormedUtf16(incoming.text);
    final clamped = NveTextInputFlutterHints.clampGraphemes(repaired, snap.maxLength);
    if (clamped != incoming.text || (forceEndComposition && incoming.composing.isValid)) {
      _controlled.withHostWrite(() {
        final sel = incoming.selection;
        final start = sel.start.clamp(0, clamped.length);
        final end = sel.end.clamp(0, clamped.length);
        _textController.value = TextEditingValue(
          text: clamped,
          selection: sel.isValid ? TextSelection(baseOffset: start, extentOffset: end) : TextSelection.collapsed(offset: clamped.length),
        );
      });
    }

    if (_controlled.userEdited(clamped)) {
      _emitTableText(TextInputTable.eventChange, clamped);
      if (widget.controller.dispatchIsSynchronous) {
        final verdict = _readCurrentVerdict();
        final value = verdict?.value ?? _controlled.appValue;
        final valueGen = verdict?.valueGen ?? _controlled.lastValueGen;
        if (_controlled.appAnswered(value, valueGen: valueGen)) {
          _applyHostText(value);
        }
        return value;
      }
    } else if (_controlled.replayPendingPublish(clamped)) {
      _applyHostText(_controlled.appValue);
      return _controlled.appValue;
    }
    return widget.controller.dispatchIsSynchronous ? _controlled.appValue : clamped;
  }

  ({String value, int valueGen})? _readCurrentVerdict() {
    final c = widget.controller;
    if (c.isDisposed) return null;
    final nodeId = widget.snapshot.nodeId;
    return c.withTree((tree) {
      final idx = tree.s.indexOf(nodeId);
      if (idx < 0) return null;
      final table = tree.s.findTable(TextInputTable.key);
      final row = tree.s.rowOf(table, idx);
      if (row < 0) return null;
      return (
        value: tree.s.str(table!, row, TextInputTable.value),
        valueGen: tree.s.facts.valueGenerationAt(idx),
      );
    });
  }

  void _onSubmitted(String _) {
    final finalText = _reconcileEditingValue(_textController.value, forceEndComposition: true);
    _emitTableText(TextInputTable.eventSubmit, finalText);
    TextInput.finishAutofillContext();
  }

  void _onFocusChanged() {
    final focused = _focusNode.hasFocus;
    if (focused == _wasFocused) return;
    _wasFocused = focused;
    if (!focused) {
      final val = _textController.value;
      if (val.composing.isValid && !val.composing.isCollapsed) {
        _reconcileEditingValue(val, forceEndComposition: true);
      }
    }
    widget.controller.reportFocus(widget.snapshot.nodeId, focused: focused);
  }

  @override
  Widget build(BuildContext context) {
    final snap = widget.snapshot;
    final textStyle = snap.textStyle.toTextStyle();
    final cursorColor = textStyle.color ?? const Color(0xFF000000);
    final masked = isSecureInput(snap.secure, snap.inputKind);
    final effectiveMultiline = snap.multiline && !masked;
    final enabled = snap.visible && !snap.disabled;
    final placeholderColor = Color.fromARGB(
      ((cursorColor.toARGB32() >>> 24) * 0.5).round().clamp(0, 255),
      (cursorColor.toARGB32() >>> 16) & 0xFF,
      (cursorColor.toARGB32() >>> 8) & 0xFF,
      cursorColor.toARGB32() & 0xFF,
    );

    return IgnorePointer(
      ignoring: !enabled,
      child: Padding(
        padding: snap.innerPadding,
        child: Stack(
          fit: StackFit.expand,
          children: <Widget>[
            if (snap.placeholder.isNotEmpty)
              ValueListenableBuilder<TextEditingValue>(
                valueListenable: _textController,
                builder: (_, val, child) => val.text.isEmpty ? child! : const SizedBox.shrink(),
                child: IgnorePointer(
                  child: Text(
                    snap.placeholder,
                    maxLines: effectiveMultiline ? null : 1,
                    overflow: effectiveMultiline ? TextOverflow.clip : TextOverflow.ellipsis,
                    textAlign: snap.textStyle.flutterAlign,
                    style: textStyle.copyWith(color: placeholderColor),
                  ),
                ),
              ),
            EditableText(
              controller: _textController,
              focusNode: _focusNode,
              style: textStyle,
              cursorColor: cursorColor,
              backgroundCursorColor: const Color(0xFF9E9E9E),
              textAlign: snap.textStyle.flutterAlign,
              readOnly: snap.readOnly || !enabled,
              obscureText: masked,
              maxLines: effectiveMultiline ? null : 1,
              keyboardType: NveTextInputFlutterHints.keyboardType(
                secure: snap.secure,
                multiline: snap.multiline,
                inputKind: snap.inputKind,
                inputMode: snap.inputMode,
              ),
              textInputAction: NveTextInputFlutterHints.inputAction(
                secure: snap.secure,
                multiline: snap.multiline,
                inputKind: snap.inputKind,
                inputMode: snap.inputMode,
              ),
              textCapitalization: NveTextInputFlutterHints.capitalization(
                secure: snap.secure,
                inputKind: snap.inputKind,
                inputMode: snap.inputMode,
                autofill: snap.autofill,
              ),
              autocorrect: NveTextInputFlutterHints.autocorrect(
                secure: snap.secure,
                inputKind: snap.inputKind,
                inputMode: snap.inputMode,
                autofill: snap.autofill,
              ),
              autofillHints: NveTextInputFlutterHints.autofillHints(snap.autofill),
              onSubmitted: _onSubmitted,
            ),
          ],
        ),
      ),
    );
  }
}
