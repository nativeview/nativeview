import 'dart:convert';
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_shortcuts_dart/nativeview_shortcuts_dart.dart';

final class _LocalShortcutsTransport implements NvServiceTransport {
  int _nextScope = 0;
  int _nextBinding = 0;
  final List<(int, ShortcutSpec)> _bindings = [];

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    final w = WireWriter();
    if (methodId == ShortcutsDirectConstants.methodPushScope) {
      final r = WireReader(request);
      r.readI32();
      r.readBool();
      r.readBool();
      r.requireEnd();
      w.putU32(++_nextScope);
      return w.toBytes();
    }
    if (methodId == ShortcutsDirectConstants.methodRegister) {
      final r = WireReader(request);
      r.readU32();
      final spec = ShortcutSpec.decodeWire(r);
      r.requireEnd();
      final id = ++_nextBinding;
      _bindings.add((id, spec));
      w.putU32(id);
      return w.toBytes();
    }
    if (methodId == ShortcutsDirectConstants.methodFormatHint) {
      final r = WireReader(request);
      ShortcutSpec.decodeWire(r);
      final plat = PlatformKeyStyle.fromRaw(r.readU32());
      r.requireEnd();
      return Uint8List.fromList(utf8.encode(plat == PlatformKeyStyle.apple ? '⌘K' : 'Ctrl+K'));
    }
    if (methodId == ShortcutsDirectConstants.methodResolve) {
      final r = WireReader(request);
      final inp = ShortcutInput.decodeWire(r);
      r.readU32();
      r.requireEnd();
      int? hit;
      for (final (id, spec) in _bindings) {
        if (spec.trigger == const KeyTriggerPhysical(PhysicalKeyCode.keyK) &&
            inp.code == 'KeyK' &&
            inp.meta) {
          hit = id;
        }
      }
      if (hit == null) {
        w.putBool(false);
      } else {
        w.putBool(true);
        w.putU32(hit);
      }
      return w.toBytes();
    }
    throw DirectException(ModStatus.unsupported.code, 'unknown method');
  }

  @override
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    NvCancelToken? cancelToken,
  }) async =>
      invokeSync(serviceId, methodId, request);

  @override
  Stream<NvRawHostEvent> events(int serviceId) => const Stream<NvRawHostEvent>.empty();
}

void main() {
  NvServiceRegistry.setDefaultTransport(_LocalShortcutsTransport());
  // #region quickstart
  final shortcuts = ShortcutsClient();

  final scope = shortcuts.pushScope(0, true, false);
  const cmdK = ShortcutSpec(
    mods: 1, // PRIMARY
    trigger: KeyTriggerPhysical(PhysicalKeyCode.keyK),
    inputPolicy: ShortcutInputPolicy.allowInTextInput,
    controlPolicy: ShortcutControlPolicy.blockOnInteractiveControl,
    preventDefault: true,
    allowRepeat: false,
  );
  final bindingId = shortcuts.register(scope, cmdK);

  final hint = shortcuts.formatHint(cmdK, PlatformKeyStyle.apple);
  assert(hint == '⌘K');

  const input = ShortcutInput(
    key: 'k',
    code: 'KeyK',
    ctrl: false,
    meta: true,
    shift: false,
    alt: false,
    repeat: false,
    inTextInput: true,
    inInteractiveControl: false,
    isComposing: false,
    keyCode: 0,
  );
  final matched = shortcuts.resolve(input, PlatformKeyStyle.apple);
  assert(matched == bindingId);
  // #endregion quickstart
  print('Dart ShortcutsClient example passed: $hint');
}
