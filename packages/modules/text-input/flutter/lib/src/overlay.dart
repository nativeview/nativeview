/// Pluggable interactive Flutter [NvTableOverlay] for `nv.text_input` ([TextInputTable]):
/// mounts a live [EditableText] with controlled-text sync ([NvControlledText] +
/// `SceneFact::ValueGeneration`), IME composition events, grapheme-safe `maxLength` clamping,
/// autofill hints, secure masking, submit, and focus/blur routing via `RuntimeEvent.tableText`.
library;

import 'package:flutter/scheduler.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_text_input_dart/nativeview_text_input_dart.dart';

import 'caret_rect.dart';
import 'hints.dart';
import 'keyboard_holder.dart';
import 'spans_controller.dart';

/// Frame-independent snapshot of one live `nv.text_input` node captured by
/// [NvTextInputFlutterOverlay].
final class NvTextInputOverlaySnapshot extends NvOverlayNodeSnapshot {
  const NvTextInputOverlaySnapshot({
    required super.nodeId,
    required super.rect,
    required super.textStyle,
    required super.visible,
    required super.disabled,
    required super.zOrder,
    super.clipRect,
    super.transform,
    required this.value,
    required this.placeholder,
    this.placeholderColorRgba,
    required this.secure, required this.multiline, required this.readOnly, this.blurOnSubmit = false,
    required this.inputKind, required this.inputMode, required this.autofill, required this.maxLength,
    required this.valueGen, required this.listeners, required this.innerPadding,
    this.spans, this.selectionStart = 0, this.selectionEnd = 0, this.selectionGen = 0,
    this.rectQueryStart = NvTextInputSelectionPolicy.textInputRectQueryLive,
    this.rectQueryEnd = NvTextInputSelectionPolicy.textInputRectQueryLive, this.rectQueryGen = 0,
  });

  final String value, placeholder;
  final int? placeholderColorRgba, autofill;
  final bool secure, multiline, readOnly, blurOnSubmit;
  final int inputKind, inputMode, maxLength, valueGen, listeners;
  final EdgeInsets innerPadding;
  final NvTextInputSpans? spans;
  final int selectionStart, selectionEnd, selectionGen, rectQueryStart, rectQueryEnd, rectQueryGen;

  @override
  bool operator ==(Object other) =>
      other is NvTextInputOverlaySnapshot &&
      other.nodeId == nodeId && other.rect == rect && other.textStyle == textStyle &&
      other.visible == visible && other.disabled == disabled && other.zOrder == zOrder &&
      other.clipRect == clipRect && other.transform == transform && other.value == value &&
      other.placeholder == placeholder && other.placeholderColorRgba == placeholderColorRgba &&
      other.secure == secure && other.multiline == multiline && other.readOnly == readOnly &&
      other.blurOnSubmit == blurOnSubmit && other.inputKind == inputKind && other.inputMode == inputMode &&
      other.autofill == autofill && other.maxLength == maxLength && other.valueGen == valueGen &&
      other.listeners == listeners && other.innerPadding == innerPadding && other.spans == spans &&
      other.selectionStart == selectionStart && other.selectionEnd == selectionEnd &&
      other.selectionGen == selectionGen && other.rectQueryStart == rectQueryStart &&
      other.rectQueryEnd == rectQueryEnd && other.rectQueryGen == rectQueryGen;

  @override
  int get hashCode => Object.hashAll(<Object?>[
        nodeId, rect, textStyle, visible, disabled, zOrder, clipRect, transform, value, placeholder,
        placeholderColorRgba, secure, multiline, readOnly, blurOnSubmit, inputKind, inputMode, autofill,
        maxLength, valueGen, listeners, innerPadding, spans, selectionStart, selectionEnd, selectionGen,
        rectQueryStart, rectQueryEnd, rectQueryGen,
      ]);
}

/// Interactive Flutter widget overlay for `nv.text_input`, mounted via [NvCanvasView.overlays].
final class NvTextInputFlutterOverlay extends NvTableOverlay<NvTextInputOverlaySnapshot> {
  const NvTextInputFlutterOverlay();

  static final Expando<NvTextInputSpansCache> _spansCacheByResources =
      Expando<NvTextInputSpansCache>('NvTextInputFlutterOverlay.spansCache');

  static NvTextInputSpansCache _spansCacheFor(NvSceneResources resources) =>
      _spansCacheByResources[resources] ??= NvTextInputSpansCache();

  @visibleForTesting
  static int debugDecodeCountFor(NvSceneResources resources) =>
      _spansCacheByResources[resources]?.decodeCount ?? 0;

  @override
  Key64 get tableKey => TextInputTable.key;

  @override
  bool get ownsKeyboardFocus => true;

  @override
  void beforePressMovesFocus() => const KeyboardHolder().hold();

  @override
  NvTextInputOverlaySnapshot? capture(
    NvSceneTree tree,
    TableReader table,
    int row,
    int index,
    Rect visualRect,
    NvTextStyle textStyle, {
    required bool visible,
    required bool disabled,
    required int zOrder,
    Rect? clipRect,
    NvAffine2D? transform,
    NvSceneResources? resources,
  }) {
    final s = tree.s;
    final secure = table.boolean(row, TextInputTable.secure);
    final inputKind = table.enumValue(row, TextInputTable.inputKind);
    final masked = isSecureInput(secure, inputKind);
    final spansId = masked ? 0 : table.resource(row, TextInputTable.spans);
    NvTextInputSpans? spans;
    if (resources != null) {
      final cache = _spansCacheFor(resources)..observeFrame(s, resources);
      if (spansId != 0) spans = cache.resolve(s, resources, spansId);
    }
    return NvTextInputOverlaySnapshot(
      nodeId: s.nodeId(index), rect: visualRect, textStyle: textStyle, visible: visible, disabled: disabled,
      zOrder: zOrder, clipRect: clipRect, transform: transform,
      value: s.str(table, row, TextInputTable.value), placeholder: s.str(table, row, TextInputTable.placeholder),
      placeholderColorRgba: table.optU32(row, TextInputTable.placeholderColor),
      secure: secure, multiline: table.boolean(row, TextInputTable.multiline),
      readOnly: table.boolean(row, TextInputTable.readOnly),
      blurOnSubmit: table.boolean(row, TextInputTable.blurOnSubmit),
      inputKind: inputKind, inputMode: table.enumValue(row, TextInputTable.inputMode),
      autofill: table.optEnumValue(row, TextInputTable.autofill),
      maxLength: table.optU32(row, TextInputTable.maxLength) ?? 0,
      valueGen: table.u32(row, TextInputTable.valueGen), listeners: table.eventMask(row, TextInputTable.eventsWord),
      innerPadding: NvTextInputFlutterHints.innerPadding(tree, index, visualRect, textStyle.fontSize),
      spans: spans,
      selectionStart: table.u32(row, TextInputTable.selectionStart), selectionEnd: table.u32(row, TextInputTable.selectionEnd),
      selectionGen: table.u32(row, TextInputTable.selectionGen), rectQueryStart: table.u32(row, TextInputTable.rectQueryStart),
      rectQueryEnd: table.u32(row, TextInputTable.rectQueryEnd), rectQueryGen: table.u32(row, TextInputTable.rectQueryGen),
    );
  }

  @override
  Widget buildOverlay(BuildContext context, NvCanvasController controller, NvTextInputOverlaySnapshot snapshot) =>
      _NvTextInputOverlayWidget(controller: controller, snapshot: snapshot);
}

class _NvTextInputOverlayWidget extends StatefulWidget {
  const _NvTextInputOverlayWidget({required this.controller, required this.snapshot});

  final NvCanvasController controller;
  final NvTextInputOverlaySnapshot snapshot;

  @override
  State<_NvTextInputOverlayWidget> createState() => _NvTextInputOverlayWidgetState();
}

class _NvTextInputOverlayWidgetState extends State<_NvTextInputOverlayWidget> {
  late final NvRichTextEditingController _textController;
  late final FocusNode _focusNode;
  final ScrollController _scrollController = ScrollController();
  final GlobalKey<EditableTextState> _editableKey = GlobalKey<EditableTextState>();
  final NvControlledText _controlled = NvControlledText();
  final NvControlledSelection _selection = NvControlledSelection();
  final NvControlledSelectionRect _selectionRect = NvControlledSelectionRect();
  final NvLiveRectInputCache _liveRectCache = NvLiveRectInputCache();
  final List<int> _rectPayload = List<int>.filled(6, 0);
  bool _rectScheduled = false;
  bool _wasFocused = false;
  bool _wasComposing = false;
  String _lastComposingText = '';

  @override
  void initState() {
    super.initState();
    final snap = widget.snapshot;
    _controlled.appPublished(snap.value, snap.value, valueGen: snap.valueGen);
    final initialSel = _selection.appPublished(
      NvTextSelection(snap.selectionStart, snap.selectionEnd),
      snap.value,
      selectionGen: snap.selectionGen,
    );
    final masked = isSecureInput(snap.secure, snap.inputKind);
    if (initialSel != null) {
      final (baseU16, extentU16) = initialSel.toUtf16Offsets(snap.value);
      _textController = NvRichTextEditingController.fromValue(
        TextEditingValue(
          text: snap.value,
          selection: TextSelection(baseOffset: baseU16, extentOffset: extentU16),
        ),
        spans: snap.spans,
        secure: masked,
      );
    } else {
      _textController = NvRichTextEditingController(
        text: snap.value,
        spans: snap.spans,
        secure: masked,
      );
    }
    _textController.addListener(_onEditingValueChanged);
    _scrollController.addListener(_onScrollChanged);
    _focusNode = FocusNode(
      debugLabel: 'NvTextInput(${snap.nodeId})',
      onKeyEvent: (_, event) => handleOverlayKeyEvent(widget.controller, widget.snapshot.nodeId, event, _wasComposing),
    )..addListener(_onFocusChanged);
    widget.controller.focusedNode.addListener(_onControllerFocusChanged);
    _scheduleSelectionRectCheck(snap);
    if (widget.controller.focusedNodeId == snap.nodeId && snap.visible && !snap.disabled) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _onControllerFocusChanged();
      });
    }
  }

  @override
  void didUpdateWidget(covariant _NvTextInputOverlayWidget oldWidget) {
    super.didUpdateWidget(oldWidget);
    final controllerChanged = !identical(oldWidget.controller, widget.controller);
    if (controllerChanged) {
      oldWidget.controller.focusedNode.removeListener(_onControllerFocusChanged);
      widget.controller.focusedNode.addListener(_onControllerFocusChanged);
    }
    final snap = widget.snapshot;
    _textController.updateSpans(
      snap.spans,
      secure: isSecureInput(snap.secure, snap.inputKind),
      notify: false,
    );
    final val = _textController.value;
    final composing = val.composing.isValid && !val.composing.isCollapsed;
    final incomingSel = NvTextSelection(snap.selectionStart, snap.selectionEnd);
    if (composing) {
      _controlled.deferAppValue(snap.value, valueGen: snap.valueGen);
      _selection.deferAppSelection(incomingSel, selectionGen: snap.selectionGen);
    } else {
      final needText = _controlled.appPublished(snap.value, val.text, valueGen: snap.valueGen);
      final effectiveText = needText ? snap.value : val.text;
      final controlledSel = _selection.appPublished(incomingSel, effectiveText, selectionGen: snap.selectionGen);
      if (needText || controlledSel != null) {
        _applyHostValue(effectiveText, controlledSelection: controlledSel);
      }
    }
    if (controllerChanged || oldWidget.snapshot.visible != snap.visible || oldWidget.snapshot.disabled != snap.disabled) {
      _onControllerFocusChanged();
    }
    if ((oldWidget.snapshot.listeners & TextInputTable.listenerSelectionRect) != 0 &&
        (snap.listeners & TextInputTable.listenerSelectionRect) == 0) {
      _selectionRect.onUnsubscribed();
      _liveRectCache.invalidate();
    }
    _scheduleSelectionRectCheck(snap);
  }

  void _scheduleSelectionRectCheck(NvTextInputOverlaySnapshot snap) {
    final runQuery = _selectionRect.hasPendingQuery(snap.rectQueryGen);
    final runLive = (snap.listeners & TextInputTable.listenerSelectionRect) != 0 && _focusNode.hasFocus;
    if ((!runQuery && !runLive) || _rectScheduled) return;
    _rectScheduled = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _rectScheduled = false;
      if (!mounted || widget.controller.isDisposed) return;
      final cur = widget.snapshot;
      if (_selectionRect.hasPendingQuery(cur.rectQueryGen)) {
        _emitSelectionRect(cur.rectQueryStart, cur.rectQueryEnd, cur.rectQueryGen);
      }
      if ((cur.listeners & TextInputTable.listenerSelectionRect) != 0 && _focusNode.hasFocus) {
        _emitSelectionRect(NvTextInputSelectionPolicy.textInputRectQueryLive, NvTextInputSelectionPolicy.textInputRectQueryLive, 0);
      }
    });
  }

  void _onScrollChanged() {
    if (mounted && (widget.snapshot.listeners & TextInputTable.listenerSelectionRect) != 0) {
      _emitSelectionRect(NvTextInputSelectionPolicy.textInputRectQueryLive, NvTextInputSelectionPolicy.textInputRectQueryLive, 0);
    }
  }

  void _emitSelectionRect(int queryStart, int queryEnd, int queryGen) {
    final snap = widget.snapshot;
    if (queryGen == 0) {
      if ((snap.listeners & TextInputTable.listenerSelectionRect) == 0) return;
    } else if (queryGen != snap.rectQueryGen || !_selectionRect.hasPendingQuery(queryGen)) {
      return;
    }
    final val = _textController.value;
    final composing = val.composing.isValid && !val.composing.isCollapsed;
    final render = _editableKey.currentState?.renderEditable;
    final scrollOff = _scrollController.hasClients ? _scrollController.offset : 0.0;
    final rtl = render != null && render.textDirection == TextDirection.rtl;
    if (queryGen == 0 && _liveRectCache.unchanged(
          text: val.text, sel: val.selection, composing: composing, field: snap.rect, pad: snap.innerPadding,
          scrollOffset: scrollOff, style: snap.textStyle, spans: snap.spans, secure: snap.secure,
          inputKind: snap.inputKind, multiline: snap.multiline, rtl: rtl)) {
      return;
    }
    final rect = measureEditableSelectionRect(
      editableKey: _editableKey, fieldRect: snap.rect, innerPadding: snap.innerPadding,
      text: val.text, liveSelection: val.selection, queryStart: queryStart, queryEnd: queryEnd,
      composing: composing, queryGen: queryGen,
    );
    if (rect == null) return;
    if (queryGen == 0) {
      _liveRectCache.record(
        text: val.text, sel: val.selection, composing: composing, field: snap.rect, pad: snap.innerPadding,
        scrollOffset: scrollOff, style: snap.textStyle, spans: snap.spans, secure: snap.secure,
        inputKind: snap.inputKind, multiline: snap.multiline, rtl: rtl);
    }
    if (!_selectionRect.shouldEmit(rect)) return;
    encodeTextInputSelectionRectPayloadInto(rect, _rectPayload);
    final delivered = widget.controller.tryDispatch(<RuntimeEvent>[
      RuntimeEvent.table(TextInputTable.key, TextInputTable.eventSelectionRect, nodeId: snap.nodeId,
          payload: _rectPayload, timestampUs: DateTime.now().microsecondsSinceEpoch),
    ]);
    if (delivered) {
      if (queryGen != 0) _selectionRect.ackQuery(queryGen);
    } else if (queryGen == 0) {
      _selectionRect.onUnsubscribed();
      _liveRectCache.invalidate();
    }
  }

  /// A field gives up a focus that it has reported. While another field reports that it lost the focus to this one, the
  /// controller has none.
  void _onControllerFocusChanged() {
    if (!mounted) return;
    final snap = widget.snapshot;
    final wantFocus = widget.controller.focusedNodeId == snap.nodeId && snap.visible && !snap.disabled;
    if (wantFocus && !_focusNode.hasFocus) {
      _focusNode.requestFocus();
    } else if (!wantFocus && _focusNode.hasFocus && _wasFocused) {
      final val = _textController.value;
      if (val.composing.isValid && !val.composing.isCollapsed) {
        _reconcileEditingValue(val, forceEndComposition: true);
      }
      if (!snap.visible || snap.disabled || widget.controller.focusedNodeId == 0) {
        _focusNode.unfocus();
      } else {
        Future<void>.microtask(() {
          if (mounted && _focusNode.hasPrimaryFocus && widget.controller.focusedNodeId != widget.snapshot.nodeId) {
            _focusNode.unfocus();
          }
        });
      }
    }
  }

  @override
  void dispose() {
    widget.controller.focusedNode.removeListener(_onControllerFocusChanged);
    if (_wasFocused && !widget.controller.isDisposed && widget.controller.focusedNodeId == widget.snapshot.nodeId) {
      _wasFocused = false;
      widget.controller.reportFocus(widget.snapshot.nodeId, focused: false);
    }
    _textController..removeListener(_onEditingValueChanged)..dispose();
    _scrollController..removeListener(_onScrollChanged)..dispose();
    _focusNode..removeListener(_onFocusChanged)..dispose();
    super.dispose();
  }

  void _applyHostValue(String value, {NvTextSelection? controlledSelection}) {
    _controlled.withHostWrite(() {
      final TextSelection nextSel;
      if (controlledSelection != null) {
        final (baseU16, extentU16) = controlledSelection.toUtf16Offsets(value);
        nextSel = TextSelection(baseOffset: baseU16, extentOffset: extentU16);
      } else {
        final sel = _textController.selection;
        nextSel = sel.isValid
            ? TextSelection(baseOffset: clampUtf16Offset(value, sel.baseOffset), extentOffset: clampUtf16Offset(value, sel.extentOffset))
            : TextSelection.collapsed(offset: value.length);
      }
      _textController.value = TextEditingValue(text: value, selection: nextSel);
      if (nextSel.isValid) _selection.recordSelection(NvTextSelection.fromUtf16Offsets(value, nextSel.baseOffset, nextSel.extentOffset));
    });
  }

  void _emitTableText(int eventId, String text, {List<int>? payload}) {
    widget.controller.dispatch(<RuntimeEvent>[
      RuntimeEvent.tableText(TextInputTable.key, eventId, text,
          nodeId: widget.snapshot.nodeId, payload: payload, timestampUs: DateTime.now().microsecondsSinceEpoch),
    ]);
  }

  void _emitSelectionIfSubscribed(NvTextSelection selection) {
    if ((widget.snapshot.listeners & TextInputTable.listenerSelectionChange) != 0) {
      widget.controller.dispatch(<RuntimeEvent>[
        RuntimeEvent.table(TextInputTable.key, TextInputTable.eventSelectionChange, nodeId: widget.snapshot.nodeId,
            payload: encodeTextInputSelectionPayload(selection), timestampUs: DateTime.now().microsecondsSinceEpoch),
      ]);
    }
  }

  void _emitCompositionIfSubscribed(int eventId, String text) {
    final bit = textInputEventBit(eventId);
    if (bit != 0 && (widget.snapshot.listeners & bit) != 0) {
      _emitTableText(eventId, NvTextInputFlutterHints.wellFormedUtf16(text));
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
      if ((snap.listeners & TextInputTable.listenerSelectionRect) != 0) {
        _emitSelectionRect(NvTextInputSelectionPolicy.textInputRectQueryLive, NvTextInputSelectionPolicy.textInputRectQueryLive, 0);
      }
      return incoming.text;
    }

    if (_wasComposing) {
      _wasComposing = false;
      final ended = _lastComposingText;
      _lastComposingText = '';
      _emitCompositionIfSubscribed(TextInputTable.eventCompositionEnd, ended);
    }

    final repaired = NvTextInputFlutterHints.wellFormedUtf16(incoming.text);
    final clamped = NvTextInputFlutterHints.clampGraphemes(repaired, snap.maxLength);
    var effectiveSel = incoming.selection;
    if (clamped != incoming.text || (forceEndComposition && incoming.composing.isValid)) {
      _controlled.withHostWrite(() {
        final sel = incoming.selection;
        final nextSel = sel.isValid
            ? TextSelection(
                baseOffset: clampUtf16Offset(clamped, sel.baseOffset),
                extentOffset: clampUtf16Offset(clamped, sel.extentOffset),
              )
            : TextSelection.collapsed(offset: clamped.length);
        effectiveSel = nextSel;
        _textController.value = TextEditingValue(text: clamped, selection: nextSel);
      });
    } else if (effectiveSel.isValid) {
      effectiveSel = TextSelection(
        baseOffset: clampUtf16Offset(clamped, effectiveSel.baseOffset),
        extentOffset: clampUtf16Offset(clamped, effectiveSel.extentOffset),
      );
    }
    final liveSelection = effectiveSel.isValid
        ? NvTextSelection.fromUtf16Offsets(clamped, effectiveSel.baseOffset, effectiveSel.extentOffset)
        : null;

    if (_controlled.userEdited(clamped)) {
      _selection.consumePendingGenOnUserEdit();
      if (liveSelection != null) {
        _selection.recordSelection(liveSelection);
      }
      _emitTableText(TextInputTable.eventChange, clamped, payload: liveSelection?.toPayload());
      if ((snap.listeners & TextInputTable.listenerSelectionRect) != 0) _scheduleSelectionRectCheck(snap);
      if (widget.controller.dispatchIsSynchronous) {
        final inBuild = SchedulerBinding.instance.schedulerPhase == SchedulerPhase.persistentCallbacks;
        if (!forceEndComposition && !inBuild && !widget.controller.isAbsorbingFrame) {
          widget.controller.tick();
          if (widget.controller.isDisposed || !mounted) return clamped;
          return _applySyncVerdict(_readCurrentVerdict(), clamped);
        }
        Future<void>.microtask(() {
          if (!mounted || widget.controller.isDisposed) return;
          if (widget.controller.isAbsorbingFrame) {
            widget.controller.scheduleTick();
            return;
          }
          widget.controller.tick();
          if (!mounted || widget.controller.isDisposed) return;
          final verdict = _readCurrentVerdict();
          if (verdict != null) {
            _applySyncVerdict(verdict, _textController.text);
          }
        });
      }
    } else if (_controlled.replayPendingPublish(clamped)) {
      final targetText = _controlled.appValue;
      final replayedSel = _selection.replayPendingPublish(targetText);
      _applyHostValue(targetText, controlledSelection: replayedSel);
      return targetText;
    } else {
      final replayedSel = _selection.replayPendingPublish(clamped);
      if (replayedSel != null) {
        _applyHostValue(clamped, controlledSelection: replayedSel);
      } else if (liveSelection != null && _selection.userSelectionChanged(liveSelection)) {
        _emitSelectionIfSubscribed(liveSelection);
      }
      if ((snap.listeners & TextInputTable.listenerSelectionRect) != 0) {
        _emitSelectionRect(NvTextInputSelectionPolicy.textInputRectQueryLive, NvTextInputSelectionPolicy.textInputRectQueryLive, 0);
      }
    }
    return widget.controller.dispatchIsSynchronous ? _controlled.appValue : clamped;
  }

  String _applySyncVerdict(
    ({String value, int valueGen, int selectionStart, int selectionEnd, int selectionGen})? verdict,
    String localText,
  ) {
    final value = verdict?.value ?? _controlled.appValue;
    final valueGen = verdict?.valueGen ?? _controlled.lastValueGen;
    final needText = _controlled.appAnswered(value, valueGen: valueGen);
    final effectiveText = needText ? value : localText;
    final controlledSel = verdict != null
        ? _selection.appPublished(
            NvTextSelection(verdict.selectionStart, verdict.selectionEnd),
            effectiveText,
            selectionGen: verdict.selectionGen,
          )
        : null;
    if (needText || controlledSel != null) {
      _applyHostValue(effectiveText, controlledSelection: controlledSel);
    }
    return value;
  }

  ({String value, int valueGen, int selectionStart, int selectionEnd, int selectionGen})? _readCurrentVerdict() {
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
        valueGen: table.u32(row, TextInputTable.valueGen),
        selectionStart: table.u32(row, TextInputTable.selectionStart),
        selectionEnd: table.u32(row, TextInputTable.selectionEnd),
        selectionGen: table.u32(row, TextInputTable.selectionGen),
      );
    });
  }

  void _onSubmitted(String _) {
    final finalText = _reconcileEditingValue(_textController.value, forceEndComposition: true);
    _emitTableText(TextInputTable.eventSubmit, finalText);
    TextInput.finishAutofillContext();
    if (!mounted || widget.controller.isDisposed) return;
    final snap = widget.snapshot;
    final singleLine = !(snap.multiline && !isSecureInput(snap.secure, snap.inputKind));
    if (singleLine && snap.blurOnSubmit && _focusNode.hasFocus && widget.controller.focusedNodeId == snap.nodeId) {
      _focusNode.unfocus();
    }
  }

  void _onFocusChanged() {
    final focused = _focusNode.hasFocus;
    if (focused == _wasFocused) return;
    _wasFocused = focused;
    if (focused) _scheduleSelectionRectCheck(widget.snapshot);
    if (!focused) {
      final val = _textController.value;
      if (val.composing.isValid && !val.composing.isCollapsed) _reconcileEditingValue(val, forceEndComposition: true);
    }
    final nodeId = widget.snapshot.nodeId;
    if (focused && widget.controller.focusedNodeId == nodeId) return;
    if (!focused && widget.controller.focusedNodeId != nodeId) return;
    widget.controller.reportFocus(nodeId, focused: focused);
  }

  @override
  Widget build(BuildContext context) {
    final snap = widget.snapshot;
    final textStyle = snap.textStyle.toTextStyle();
    final cursorColor = textStyle.color ?? const Color(0xFF000000);
    final masked = isSecureInput(snap.secure, snap.inputKind);
    final effectiveMultiline = snap.multiline && !masked;
    final enabled = snap.visible && !snap.disabled;
    final placeholderColor = snap.placeholderColorRgba != null
        ? Color.fromARGB((snap.placeholderColorRgba! >>> 24) & 0xFF, snap.placeholderColorRgba! & 0xFF,
            (snap.placeholderColorRgba! >>> 8) & 0xFF, (snap.placeholderColorRgba! >>> 16) & 0xFF)
        : Color.fromARGB(((cursorColor.toARGB32() >>> 24) * 0.5).round().clamp(0, 255),
            (cursorColor.toARGB32() >>> 16) & 0xFF, (cursorColor.toARGB32() >>> 8) & 0xFF, cursorColor.toARGB32() & 0xFF);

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
              key: _editableKey,
              controller: _textController,
              focusNode: _focusNode,
              scrollController: _scrollController,
              // Presses on the surface are inside the canvas's tap region: press focus decides.
              groupId: widget.controller,
              style: textStyle,
              cursorColor: cursorColor,
              backgroundCursorColor: const Color(0xFF9E9E9E),
              textAlign: snap.textStyle.flutterAlign,
              readOnly: snap.readOnly || !enabled,
              obscureText: masked,
              maxLines: effectiveMultiline ? null : 1,
              keyboardType: NvTextInputFlutterHints.keyboardType(secure: snap.secure, multiline: snap.multiline, inputKind: snap.inputKind, inputMode: snap.inputMode),
              textInputAction: NvTextInputFlutterHints.inputAction(secure: snap.secure, multiline: snap.multiline, inputKind: snap.inputKind, inputMode: snap.inputMode),
              textCapitalization: NvTextInputFlutterHints.capitalization(secure: snap.secure, inputKind: snap.inputKind, inputMode: snap.inputMode, autofill: snap.autofill),
              autocorrect: NvTextInputFlutterHints.autocorrect(secure: snap.secure, inputKind: snap.inputKind, inputMode: snap.inputMode, autofill: snap.autofill),
              autofillHints: NvTextInputFlutterHints.autofillHints(snap.autofill),
              onSubmitted: _onSubmitted,
            ),
          ],
        ),
      ),
    );
  }
}
