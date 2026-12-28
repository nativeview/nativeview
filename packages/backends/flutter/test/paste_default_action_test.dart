import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/support.dart';

final class _PasteFakeController extends ChangeNotifier implements NvCanvasController {
  _PasteFakeController(this._scene);
  final SceneReader _scene;
  final ValueNotifier<int> _close = ValueNotifier<int>(0);
  final ValueNotifier<int> _focused = ValueNotifier<int>(0);
  final List<({int nodeId, String? text, int modifiers})> pastes =
      <({int nodeId, String? text, int modifiers})>[];
  void Function()? onPasteHook;
  bool preventPasteDefault = false;
  bool _disposed = false;

  void setFocused(int id) => _focused.value = id;
  @override bool get isDisposed => _disposed;
  @override bool get isAbsorbingFrame => false;
  @override bool get isPairConnected => false;
  @override bool get dispatchIsSynchronous => true;
  @override ValueListenable<int> get closeRequestTarget => _close;
  @override final ValueNotifier<bool> interceptsBack = ValueNotifier<bool>(false);
  @override ValueListenable<int> get focusedNode => _focused;
  @override int get focusedNodeId => _focused.value;
  @override String? get defaultFontFamily => null;
  @override NvSceneResources get resources => InMemorySceneResources(const <int, (Key64, Uint8List)>{});
  ValueListenable<int> get colorScheme => ValueNotifier<int>(0);
  @override T withTree<T>(T Function(NvSceneTree tree) read) => read(NvSceneTree(_scene));
  @override void dispatch(List<RuntimeEvent> events) {}
  @override void reportFocus(int nodeId, {required bool focused}) {
    _focused.value = focused ? nodeId : (_focused.value == nodeId ? 0 : _focused.value);
  }
  @override void setViewport(Size size, double devicePixelRatio) {}
  @override void setGestureSettings({required double touchSlop}) {}
  @override void setReducedMotion(bool reduced) {}
  void syncOverlayLeafMeasurers(List<NvTableOverlay<NvOverlayNodeSnapshot>>? overlays) {}
  void reportHostLeaves(List<NvTableLeaf> leaves) {}
  void reportWindowMetrics({
    double safeTop = 0, double safeRight = 0, double safeBottom = 0, double safeLeft = 0,
    Uint8List? displayCutoutReport, NvDisplayCornerRadiiData? displayCornerRadii,
  }) {}
  @override bool isKeyDefaultPrevented(int disposition) =>
      (disposition & nvInputDispositionMask) == nvInputDispositionConsumedPreventDefault;
  @override int forwardKeyDisposition(String key, String code,
      {required bool down, int modifiers = 0, bool composing = false, int keyCode = 0, int? nodeId}) =>
      nvInputDispositionPassThrough;
  @override bool forwardKey(String key, String code,
      {required bool down, int modifiers = 0, bool composing = false, int keyCode = 0}) => false;
  @override int forwardPasteDisposition({String? text, String? html, int modifiers = 0, int? nodeId}) {
    final target = (nodeId ?? focusedNodeId) != 0 ? (nodeId ?? focusedNodeId) : rootNodeId;
    pastes.add((nodeId: target, text: text, modifiers: modifiers));
    onPasteHook?.call();
    return preventPasteDefault ? nvInputDispositionConsumedPreventDefault : nvInputDispositionPassThrough;
  }
  bool handleSelectionKey(String key, int modifiers) => false;
  @override void dispose() { _disposed = true; _close.dispose(); _focused.dispose(); super.dispose(); }
  @override dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

final class _EditableOverlaySnap extends NvOverlayNodeSnapshot {
  const _EditableOverlaySnap({
    required super.nodeId,
    required super.rect,
    required super.textStyle,
    required super.visible,
    required super.disabled,
    required super.zOrder,
    super.clipRect,
    super.transform,
  });
}

final class _TestEditableOverlay extends NvTableOverlay<_EditableOverlaySnap> {
  const _TestEditableOverlay({
    required this.targetNodeId,
    required this.textController,
    required this.focusNode,
    required this.onChanged,
    this.readOnly = false,
  });

  final int targetNodeId;
  final TextEditingController textController;
  final FocusNode focusNode;
  final void Function(String) onChanged;
  final bool readOnly;

  @override Key64 get tableKey => VisualTable.key;
  @override bool get ownsKeyboardFocus => true;

  @override
  _EditableOverlaySnap? capture(
    NvSceneTree tree, TableReader table, int row, int index, Rect visualRect, NvTextStyle textStyle, {
    required bool visible, required bool disabled, required int zOrder,
    Rect? clipRect, NvAffine2D? transform, NvSceneResources? resources,
  }) {
    final nodeId = tree.s.nodeId(index);
    return nodeId == targetNodeId
        ? _EditableOverlaySnap(
            nodeId: nodeId,
            rect: visualRect,
            textStyle: textStyle,
            visible: visible,
            disabled: disabled,
            zOrder: zOrder,
            clipRect: clipRect,
            transform: transform,
          )
        : null;
  }

  @override
  Widget buildOverlay(BuildContext context, NvCanvasController controller, _EditableOverlaySnap snapshot) =>
      EditableText(
        controller: textController,
        focusNode: focusNode,
        style: const TextStyle(color: Color(0xFF000000), fontSize: 14),
        cursorColor: const Color(0xFF000000),
        backgroundCursorColor: const Color(0xFF888888),
        readOnly: readOnly,
        onChanged: onChanged,
      );
}

void main() {
  Future<void> sendPasteShortcut(WidgetTester tester) async {
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await tester.sendKeyEvent(LogicalKeyboardKey.keyV);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    await tester.pump();
  }

  testWidgets('Flutter paste respects prevent_default, applies permitted selection replacement once, guards readOnly and focus changes',
      (tester) async {
    Completer<String?>? pendingClipboard;
    String? clipboardText = 'WORLD';
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(SystemChannels.platform, (call) async {
      if (call.method == 'Clipboard.getData') {
        final c = pendingClipboard;
        if (c != null) {
          final v = await c.future;
          return <String, dynamic>{'text': v};
        }
        return <String, dynamic>{'text': clipboardText};
      }
      return null;
    });
    addTearDown(() => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(SystemChannels.platform, null));

    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 300, 120));
    final inputNode = b.node(const Rect.fromLTWH(10, 10, 200, 40), parent: root);
    b.bits(visualShape, inputNode, VisualTable.background, packRgba(255, 255, 255));
    final controller = _PasteFakeController(b.build());
    addTearDown(controller.dispose);

    final textCtrl = TextEditingController.fromValue(const TextEditingValue(
      text: 'hello earth!',
      selection: TextSelection(baseOffset: 6, extentOffset: 11),
    ));
    final editFocus = FocusNode(debugLabel: 'editable');
    final otherFocus = FocusNode(debugLabel: 'other');
    addTearDown(() { textCtrl.dispose(); editFocus.dispose(); otherFocus.dispose(); });
    final changes = <String>[];
    var isReadOnly = false;

    Widget buildHost() => Directionality(
          textDirection: TextDirection.ltr,
          child: SizedBox(
            width: 300,
            height: 120,
            child: Column(
              children: <Widget>[
                Expanded(
                  child: NvCanvasView(
                    controller: controller,
                    autofocus: true,
                    overlays: <NvTableOverlay<NvOverlayNodeSnapshot>>[
                      _TestEditableOverlay(
                        targetNodeId: inputNode,
                        textController: textCtrl,
                        focusNode: editFocus,
                        readOnly: isReadOnly,
                        onChanged: changes.add,
                      ),
                    ],
                  ),
                ),
                Focus(focusNode: otherFocus, child: const SizedBox(width: 10, height: 10)),
              ],
            ),
          ),
        );

    await tester.pumpWidget(buildHost());
    await tester.pump();

    // 1. Unfocused canvas paste routes to rootNodeId (top-level constant).
    controller.setFocused(0);
    await sendPasteShortcut(tester);
    expect(controller.pastes.length, 1);
    expect(controller.pastes.single.nodeId, rootNodeId);
    expect(controller.pastes.single.text, 'WORLD');

    // 2. Focus editable overlay: prevented paste must NOT mutate text or fire onChanged.
    editFocus.requestFocus();
    controller.setFocused(inputNode);
    await tester.pump();
    controller.preventPasteDefault = true;
    await sendPasteShortcut(tester);
    expect(controller.pastes.length, 2);
    expect(controller.pastes.last.nodeId, inputNode);
    expect(textCtrl.text, 'hello earth!');
    expect(changes, isEmpty);

    // 3. Permitted paste replaces active selection [6, 11) with 'WORLD' exactly once.
    controller.preventPasteDefault = false;
    await sendPasteShortcut(tester);
    expect(controller.pastes.length, 3);
    expect(textCtrl.text, 'hello WORLD!');
    expect(textCtrl.selection, const TextSelection.collapsed(offset: 11));
    expect(changes, <String>['hello WORLD!']);

    // 4. Focus moves away while async clipboard read is pending -> stale paste is dropped!
    pendingClipboard = Completer<String?>();
    await sendPasteShortcut(tester);
    otherFocus.requestFocus();
    controller.setFocused(0);
    await tester.pump();
    pendingClipboard.complete('STALE');
    pendingClipboard = null;
    await tester.pump();
    expect(controller.pastes.length, 3, reason: 'stale paste after focus change must not dispatch');
    expect(textCtrl.text, 'hello WORLD!');

    // 5. Read-only EditableText must not be mutated on permitted paste.
    isReadOnly = true;
    await tester.pumpWidget(buildHost());
    editFocus.requestFocus();
    controller.setFocused(inputNode);
    await tester.pump();
    clipboardText = 'DENIED';
    await sendPasteShortcut(tester);
    expect(controller.pastes.length, 4);
    expect(textCtrl.text, 'hello WORLD!', reason: 'readOnly control must reject default insertion');

    // 6. If on_paste moves focus away without prevent_default(), neither A nor B receives paste!
    isReadOnly = false;
    await tester.pumpWidget(buildHost());
    editFocus.requestFocus();
    controller.setFocused(inputNode);
    await tester.pump();
    clipboardText = 'MOVED';
    controller.onPasteHook = () {
      otherFocus.requestFocus();
      controller.setFocused(0);
    };
    await sendPasteShortcut(tester);
    controller.onPasteHook = null;
    expect(controller.pastes.length, 5);
    expect(textCtrl.text, 'hello WORLD!', reason: 'focus move inside on_paste must block default insertion');
  });
}
