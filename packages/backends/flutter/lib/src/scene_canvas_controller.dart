/// An [NvCanvasController] over in-memory [SceneReader] frames, without a native runtime session:
/// previews, showcase apps, and widget tests publish frames (e.g. from [SceneBuilder]) and handle
/// dispatched events in Dart.
library;

import 'dart:ffi' as ffi;
import 'dart:ui' show Offset, Size;

import 'package:flutter/foundation.dart';
import 'package:flutter/scheduler.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_host/ffi.dart';

import 'canvas_controller.dart';
import 'scene_tree.dart';

class NvSceneCanvasController extends ChangeNotifier implements NvCanvasController {
  NvSceneCanvasController({SceneReader? scene, required NvSceneResources resources})
      : _scene = scene,
        _resources = resources {
    if (scene != null) _syncCloseRequest(scene);
    nvRegisterCanvasNotifier(this, () { if (!_disposed) notifyListeners(); });
  }

  SceneReader? _scene;
  final NvSceneResources _resources;
  final ValueNotifier<int> _closeTarget = ValueNotifier<int>(0);
  final ValueNotifier<int> _focused = ValueNotifier<int>(0);
  final NvTreeWalk _walk = NvTreeWalk();
  bool _disposed = false;
  bool _closeSyncPending = false;
  int _frameCount = 0;

  /// The current frame; only valid once one is published.
  SceneReader get currentScene => _scene!;

  /// Replaces the current frame with [next] (adopting its `close_target` fact) and, unless
  /// [notify] is off (a frame rebuilt during layout, e.g. from [setViewport]), notifies listeners
  /// like a runtime tick that publishes a frame.
  void publish(SceneReader next, {bool notify = true}) {
    _scene = next;
    _frameCount++;
    if (notify) {
      _syncCloseRequest(next);
      notifyListeners();
    } else if (!_closeSyncPending &&
        (_closeTarget.value != next.facts.closeTarget || interceptsBack.value != _handlesBack(next.facts))) {
      // setViewport can publish several frames during layout. PopScope may rebuild only
      // after layout and must see the latest scene, including a subsequent normal publish.
      _closeSyncPending = true;
      SchedulerBinding.instance.addPostFrameCallback((_) {
        _closeSyncPending = false;
        if (!_disposed) _syncCloseRequest(currentScene);
      });
    }
  }

  bool _handlesBack(SceneFacts facts) => facts.closeTarget != 0 || facts.backHandler != 0;

  void _syncCloseRequest(SceneReader scene) {
    _closeTarget.value = scene.facts.closeTarget;
    interceptsBack.value = _handlesBack(scene.facts);
  }

  /// Applies dispatched [events] (already forwarded to [onEvent]) to the app state.
  @protected
  void handleEvents(List<RuntimeEvent> events) {}

  @override
  RuntimeSession get session => throw UnimplementedError('$runtimeType has no native RuntimeSession');
  @override
  ValueChanged<RuntimeEvent>? onEvent;
  @override
  ValueChanged<RuntimeEvent>? onAppEvent;
  @override
  Exception? lastError;
  @override
  int get lastTickDemand => nvTickDemandIdle;
  @override
  bool get hasDeferredTickTimer => false;
  @override
  double get lastFrameDelta => 0;
  @override
  int get frameCount => _frameCount;
  @override
  bool get isDisposed => _disposed;
  @override
  bool get isAbsorbingFrame => false;
  @override
  bool get isPairConnected => false;
  @override
  bool get dispatchIsSynchronous => true;
  @override
  ValueListenable<int> get closeRequestTarget => _closeTarget;
  @override
  final ValueNotifier<bool> interceptsBack = ValueNotifier<bool>(false);
  @override
  ValueListenable<int> get focusedNode => _focused;
  @override
  int get focusedNodeId => _focused.value;
  @override
  String? get defaultFontFamily => null;
  @override
  int get cachedParagraphCount => 0;
  @override
  NvSceneResources get resources => _resources;
  @override
  void attachApp(ffi.DynamicLibrary app, {String symbol = 'nv_get_interface'}) {}
  @override
  void detachApp() {}
  @override
  void pair(String uri, {String token = ''}) {}
  @override
  void unpair() {}
  @override
  void submitFrame(Uint8List nv02) {}
  @override
  bool setProps(Map<String, Object?> props) => false;
  @override
  void restoreState(Uint8List state) {}
  @override
  bool applyHotPatch(Uint8List patch) => false;
  @override
  void sendCommand(String name, [Map<String, Object?> args = const <String, Object?>{}]) {}
  @override
  T withTree<T>(T Function(NvSceneTree tree) read) => read(NvSceneTree(currentScene, resources: _resources));

  @override
  void dispatch(List<RuntimeEvent> events) {
    if (_disposed || events.isEmpty) return;
    final listener = onEvent;
    if (listener != null) {
      events.forEach(listener);
    }
    handleEvents(events);
  }

  @override
  int dispatchPointer(RuntimeEvent sample) {
    if (!_disposed) onEvent?.call(sample);
    return 0;
  }

  @override
  bool dispatchWheel(int nodeId, Offset delta, {int timestampUs = 0}) => false;

  @override
  void reportFocus(int nodeId, {required bool focused}) {
    if (_disposed) return;
    if (focused) {
      _focused.value = nodeId;
    } else if (_focused.value == nodeId) {
      _focused.value = 0;
    }
  }

  /// Moves focus to [nodeId] (`0`: none) as the runtime would after a press or Tab.
  @protected
  void moveFocus(int nodeId) => _focused.value = nodeId;

  @override
  void setViewport(Size size, double devicePixelRatio) {}
  @override
  void setGestureSettings({required double touchSlop}) {}
  @override
  void setReducedMotion(bool reduced) {}

  /// The deepest node of the current frame under [point] (raw `NodeId`, `0`: nothing).
  @override
  int? pressHit(Offset point) {
    if (_disposed || _scene == null) return null;
    return withTree((t) {
      final index = t.deepestAt(point, (_) => true, walk: _walk);
      return index == null ? 0 : t.s.nodeId(index);
    });
  }

  @override
  void focusOnPress(int hit) {}
  @override
  int? scrollableAt(Offset point) => null;
  @override
  bool isBlockedByModalBackdrop(Offset point) =>
      !_disposed && _scene != null && withTree((t) => t.isBlockedByModalBackdrop(point, walk: _walk));
  @override
  bool forwardCloseKey(String key, {String code = '', required bool down, bool repeat = false}) => false;
  @override
  bool forwardCloseKeyPress(String key, {String code = ''}) => false;
  @override
  bool isKeyDefaultPrevented(int disposition) =>
      (disposition & nvInputDispositionMask) == nvInputDispositionConsumedPreventDefault;
  @override
  int forwardKeyDisposition(String key, String code,
          {required bool down, int modifiers = 0, bool composing = false, int keyCode = 0, int? nodeId}) =>
      forwardKey(key, code, down: down, modifiers: modifiers, composing: composing, keyCode: keyCode)
          ? nvInputDispositionConsumed
          : nvInputDispositionPassThrough;
  @override
  int forwardPasteDisposition({String? text, String? html, int modifiers = 0, int? nodeId}) =>
      nvInputDispositionPassThrough;
  @override
  bool forwardKey(String key, String code,
          {required bool down, int modifiers = 0, bool composing = false, int keyCode = 0}) =>
      false;
  @override
  bool traverseFocus({required bool reverse, int flags = nvFocusTraverseNoWrap | nvFocusTraverseScrollIntoView}) =>
      false;
  @override
  void applyTickDemand(int demand, int nextTickMs) {}
  @override
  void scheduleTick() {}
  @override
  MemoryTrimReport? notifyMemoryPressure(NvMemoryPressureLevel level) => null;
  @override
  bool tick([double dtSeconds = 0]) => false;

  @override
  void dispose() {
    _disposed = true;
    _closeTarget.dispose();
    interceptsBack.dispose();
    _focused.dispose();
    super.dispose();
  }
}
