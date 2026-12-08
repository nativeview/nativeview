// Live `libnv_runtime` + kitchen-sink keyboard, focus, and module-free `NvTableOverlay` E2E suite:
// exercises real Tab / Shift+Tab / primary-press focus movement, hardware KeyDown / KeyUp
// (printable '/', Primary+K shortcut, Enter button activation, Backspace, Escape close-request)
// through `dispatch_events_ex`, plus generic `NvTableOverlay` focus handoff against real
// `NvSceneView` frames (zero synthetic controllers or module dependencies).
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/live_runtime.dart';

int _findTestIdInTree(NvSceneTree t, String testId) {
  final table = t.s.findTable(DebugIdTable.key);
  for (var i = 1; i < t.s.nodeCapacity; i++) {
    final r = t.s.rowOf(table, i);
    if (r >= 0 && t.s.str(table!, r, DebugIdTable.testId) == testId) {
      return t.s.nodeId(i);
    }
  }
  return 0;
}

int _byTestId(NvCanvasController c, String testId) => c.withTree((t) => _findTestIdInTree(t, testId));

String _textByTestId(NvCanvasController c, String testId) => c.withTree((t) {
      final id = _findTestIdInTree(t, testId);
      if (id == 0) return '';
      final idx = t.s.indexOf(id);
      if (idx < 0) return '';
      final table = t.s.findTable(TextTable.key);
      final row = t.s.rowOf(table, idx);
      return row >= 0 ? t.s.str(table!, row, TextTable.text) : '';
    });

void main() {
  late NvCanvasController c;
  final seen = <RuntimeEvent>[];

  setUp(() {
    c = openKitchenSink()..onEvent = seen.add;
    seen.clear();
  });

  tearDown(() {
    if (!c.isDisposed) {
      c.dispose();
    }
  });

  testWidgets('Tab / Shift+Tab focus, hardware keys (/, Primary+K, Enter, Backspace, Escape) round-trip through libnv_runtime',
      (tester) async {
    const surface = Size(900, 1200);
    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: Align(
        alignment: Alignment.topLeft,
        child: SizedBox.fromSize(size: surface, child: NvCanvasView(controller: c, autofocus: true)),
      ),
    ));
    await settle(tester, c);
    expect(c.frameCount, greaterThan(0));
    final initialFrameId = c.session.metrics().frameId;
    expect(initialFrameId, greaterThan(0));

    // 1. Real Tab / Shift+Tab focus traversal through libnv_runtime FocusTraversalPolicy.
    seen.clear();
    expect(await tester.sendKeyEvent(LogicalKeyboardKey.tab), isTrue);
    await settle(tester, c);
    final firstFocused = c.focusedNodeId;
    expect(firstFocused, isNot(0), reason: 'first Tab moves focus into live scene');
    expect(seen.any((e) => e.interaction == NvInteractionEvent.focus && e.nodeId == firstFocused), isTrue);

    seen.clear();
    expect(await tester.sendKeyEvent(LogicalKeyboardKey.tab), isTrue);
    await settle(tester, c);
    final secondFocused = c.focusedNodeId;
    expect(secondFocused, isNot(0));
    expect(secondFocused, isNot(firstFocused), reason: 'second Tab advances to next focusable');
    expect(seen.any((e) => e.interaction == NvInteractionEvent.blur && e.nodeId == firstFocused), isTrue);
    expect(seen.any((e) => e.interaction == NvInteractionEvent.focus && e.nodeId == secondFocused), isTrue);

    // Shift+Tab returns to the first focusable node.
    seen.clear();
    await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
    expect(await tester.sendKeyEvent(LogicalKeyboardKey.tab), isTrue);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
    await settle(tester, c);
    expect(c.focusedNodeId, firstFocused, reason: 'Shift+Tab reverses back to first focusable');

    // 2. Real printable '/' and Primary+K shortcuts through dispatch_events_ex -> updated NvSceneView text.
    // Focus a non-text button first (the first focusable in kitchen-sink may be a search TextInput
    // which sets NV_EVENT_FLAG_IN_TEXT_INPUT and suppresses plain '/').
    final modalOpener = _byTestId(c, 'ks-shortcut-modal-open');
    expect(modalOpener, isNot(0));
    c.reportFocus(modalOpener, focused: true);
    await settle(tester, c);
    expect(_textByTestId(c, 'ks-shortcut-status'), 'cmdk=0 slash=0');
    final frameBeforeSlash = c.session.metrics().frameId;
    seen.clear();
    await tester.sendKeyEvent(LogicalKeyboardKey.slash);
    await settle(tester, c);
    expect(seen.any((e) => e.interaction == NvInteractionEvent.keyDown && e.key == '/' && e.code == 'Slash'), isTrue);
    expect(seen.any((e) => e.interaction == NvInteractionEvent.keyUp && e.code == 'Slash'), isTrue);
    expect(c.session.metrics().frameId, greaterThan(frameBeforeSlash));
    expect(_textByTestId(c, 'ks-shortcut-status'), 'cmdk=0 slash=1',
        reason: 'live libnv_runtime processed printable / shortcut and republished scene');

    final primaryKey = Platform.isMacOS ? LogicalKeyboardKey.metaLeft : LogicalKeyboardKey.controlLeft;
    final frameBeforeCmdK = c.session.metrics().frameId;
    seen.clear();
    await tester.sendKeyDownEvent(primaryKey);
    await tester.sendKeyEvent(LogicalKeyboardKey.keyK);
    await tester.sendKeyUpEvent(primaryKey);
    await settle(tester, c);
    expect(c.session.metrics().frameId, greaterThan(frameBeforeCmdK));
    expect(_textByTestId(c, 'ks-shortcut-status'), 'cmdk=1 slash=1',
        reason: 'live libnv_runtime processed Primary+K shortcut and republished scene');

    // 3. Enter on focused button activates it in live libnv_runtime (removes row 0 + opens modal; Escape closes modal).
    final remove0 = _byTestId(c, 'ks-recovery-remove-0');
    expect(remove0, isNot(0));
    expect(_byTestId(c, 'ks-recovery-row-0'), isNot(0));
    c.reportFocus(remove0, focused: true);
    await settle(tester, c);
    expect(c.focusedNodeId, remove0);

    final frameBeforeEnter = c.session.metrics().frameId;
    seen.clear();
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await settle(tester, c);
    expect(seen.any((e) => e.interaction == NvInteractionEvent.keyDown && e.nodeId == remove0 && e.key == 'Enter'), isTrue);
    expect(c.session.metrics().frameId, greaterThan(frameBeforeEnter));
    expect(_byTestId(c, 'ks-recovery-row-0'), 0, reason: 'Enter activated ks-recovery-remove-0 inside libnv_runtime');

    c.reportFocus(modalOpener, focused: true);
    await settle(tester, c);
    expect(c.closeRequestTarget.value, 0);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await settle(tester, c);
    expect(c.closeRequestTarget.value, isNot(0), reason: 'Enter on ks-shortcut-modal-open opened scoped modal');

    final frameBeforeEsc = c.session.metrics().frameId;
    expect(await tester.sendKeyEvent(LogicalKeyboardKey.escape), isTrue);
    await settle(tester, c);
    expect(c.session.metrics().frameId, greaterThan(frameBeforeEsc));
    expect(c.closeRequestTarget.value, 0, reason: 'Escape close-request closed modal via libnv_runtime');

    // 4. Focusing a real TextInput node suppresses plain '/' shortcut and routes Backspace / printable keys to it.
    final inputNode = _byTestId(c, 'ks-shortcut-input');
    expect(inputNode, isNot(0));
    c.reportFocus(inputNode, focused: true);
    await settle(tester, c);
    expect(c.focusedNodeId, inputNode);

    seen.clear();
    await tester.sendKeyEvent(LogicalKeyboardKey.slash);
    await tester.sendKeyEvent(LogicalKeyboardKey.backspace);
    await settle(tester, c);
    expect(seen.any((e) => e.interaction == NvInteractionEvent.keyDown && e.nodeId == inputNode && e.code == 'Slash'), isTrue);
    expect(seen.any((e) => e.interaction == NvInteractionEvent.keyDown && e.nodeId == inputNode && e.key == 'Backspace'), isTrue);
    expect(_textByTestId(c, 'ks-shortcut-status'), 'cmdk=1 slash=1',
        reason: 'plain / shortcut stays suppressed while live TextInput node is focused');
  });

  testWidgets('module-free NvTableOverlay mounts over live libnv_runtime node and hands focus back on Tab', (tester) async {
    const surface = Size(900, 1200);
    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: Align(
        alignment: Alignment.topLeft,
        child: SizedBox.fromSize(
          size: surface,
          child: NvCanvasView(
            controller: c,
            overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[_TestIdOverlay('ks-shortcut-input')],
            autofocus: true,
          ),
        ),
      ),
    ));
    await settle(tester, c);

    final inputNode = _byTestId(c, 'ks-shortcut-input');
    final modalOpener = _byTestId(c, 'ks-shortcut-modal-open');
    expect(inputNode, isNot(0));
    expect(modalOpener, isNot(0));

    final (scroller, targetY) = c.withTree((t) {
      var scrollId = 0;
      for (var i = 1; i < t.s.nodeCapacity; i++) {
        if (t.s.isLive(i) && t.isScrollContainer(i) && !t.isDisplayNone(i) &&
            t.contentSize(i).height > t.rectOf(i).height + 50) {
          scrollId = t.s.nodeId(i);
          break;
        }
      }
      return (scrollId, t.visualRect(t.s.indexOf(inputNode)).top);
    });
    if (scroller != 0 && targetY > 900) {
      c.session.scrollBy(scroller, 0, targetY - 200);
      c.tick();
      await settle(tester, c);
    }

    final editableFinder = find.byKey(ValueKey<int>(inputNode));
    expect(editableFinder, findsOneWidget);

    await tester.tap(editableFinder);
    await settle(tester, c);
    expect(c.focusedNodeId, inputNode);
    expect(tester.widget<EditableText>(editableFinder).focusNode.hasFocus, isTrue);

    // Tab moves focus off the mounted Flutter overlay onto the next live canvas control and
    // returns primary focus to NvCanvasView so Enter activates ks-shortcut-modal-open.
    expect(await tester.sendKeyEvent(LogicalKeyboardKey.tab), isTrue);
    await settle(tester, c);
    expect(c.focusedNodeId, modalOpener);
    expect(tester.widget<EditableText>(editableFinder).focusNode.hasFocus, isFalse);

    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await settle(tester, c);
    expect(c.closeRequestTarget.value, isNot(0), reason: 'canvas reclaimed primary focus after Tab off overlay');

    expect(await tester.sendKeyEvent(LogicalKeyboardKey.escape), isTrue);
    await settle(tester, c);
    expect(c.closeRequestTarget.value, 0);
  });
}

final class _TestIdSnap extends NvOverlayNodeSnapshot {
  const _TestIdSnap({
    required super.nodeId,
    required super.rect,
    required super.textStyle,
    required super.visible,
    required super.disabled,
    required super.zOrder,
    super.clipRect,
    super.transform,
  });

  @override
  bool operator ==(Object other) =>
      other is _TestIdSnap &&
      other.nodeId == nodeId &&
      other.rect == rect &&
      other.visible == visible &&
      other.disabled == disabled;

  @override
  int get hashCode => Object.hash(nodeId, rect, visible, disabled);
}

final class _TestIdOverlay extends NvTableOverlay<_TestIdSnap> {
  const _TestIdOverlay(this.targetTestId);
  final String targetTestId;

  @override
  Key64 get tableKey => DebugIdTable.key;

  @override
  bool get suppressesTablePainter => false;

  @override
  bool get ownsKeyboardFocus => true;

  @override
  _TestIdSnap? capture(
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
    if (tree.s.str(table, row, DebugIdTable.testId) != targetTestId) return null;
    return _TestIdSnap(
      nodeId: tree.s.nodeId(index),
      rect: visualRect,
      textStyle: textStyle,
      visible: visible,
      disabled: disabled,
      zOrder: zOrder,
      clipRect: clipRect,
      transform: transform,
    );
  }

  @override
  Widget buildOverlay(BuildContext context, NvCanvasController controller, _TestIdSnap snapshot) =>
      _OverlayProbeField(controller: controller, snapshot: snapshot);
}

class _OverlayProbeField extends StatefulWidget {
  const _OverlayProbeField({required this.controller, required this.snapshot});
  final NvCanvasController controller;
  final _TestIdSnap snapshot;

  @override
  State<_OverlayProbeField> createState() => _OverlayProbeFieldState();
}

class _OverlayProbeFieldState extends State<_OverlayProbeField> {
  final TextEditingController _text = TextEditingController();
  late final FocusNode _focus = FocusNode()..addListener(_onFocus);

  @override
  void initState() {
    super.initState();
    widget.controller.focusedNode.addListener(_onControllerFocus);
  }

  void _onFocus() {
    if (_focus.hasFocus && widget.controller.focusedNodeId != widget.snapshot.nodeId) {
      widget.controller.reportFocus(widget.snapshot.nodeId, focused: true);
    } else if (!_focus.hasFocus && widget.controller.focusedNodeId == widget.snapshot.nodeId) {
      widget.controller.reportFocus(widget.snapshot.nodeId, focused: false);
    }
  }

  void _onControllerFocus() {
    if (!mounted) return;
    final want = widget.controller.focusedNodeId == widget.snapshot.nodeId;
    if (want && !_focus.hasFocus) {
      _focus.requestFocus();
    } else if (!want && _focus.hasFocus) {
      Future<void>.microtask(() {
        if (mounted && _focus.hasPrimaryFocus && widget.controller.focusedNodeId != widget.snapshot.nodeId) {
          _focus.unfocus();
        }
      });
    }
  }

  @override
  void dispose() {
    widget.controller.focusedNode.removeListener(_onControllerFocus);
    _text.dispose();
    _focus
      ..removeListener(_onFocus)
      ..dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => EditableText(
        key: ValueKey<int>(widget.snapshot.nodeId),
        controller: _text,
        focusNode: _focus,
        style: widget.snapshot.textStyle.toTextStyle(),
        cursorColor: const Color(0xFF000000),
        backgroundCursorColor: const Color(0xFF9E9E9E),
      );
}
