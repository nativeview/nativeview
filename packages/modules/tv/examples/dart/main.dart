import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_tv_dart/nativeview_tv_dart.dart';

final class _LocalTvTransport implements NvServiceTransport {
  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    final w = WireWriter();
    if (methodId == TvDirectConstants.methodRegisterNodes) return Uint8List(0);
    if (methodId == TvDirectConstants.methodSetFocus) {
      w.putBool(true);
      return w.toBytes();
    }
    if (methodId == TvDirectConstants.methodHandleInput) {
      final r = WireReader(request);
      final inp = RemoteInput.decodeWire(r);
      r.requireEnd();
      final FocusOutcome out =
          inp.action == RemoteAction.moveRight ? const FocusOutcomeMoved(2) : FocusOutcomeAction(inp.action);
      out.encodeWire(w);
      return w.toBytes();
    }
    if (methodId == TvDirectConstants.methodOverscanForViewport) {
      final r = WireReader(request);
      final width = r.readF32(), height = r.readF32(), ratio = r.readF32();
      r.requireEnd();
      TvOverscanInsets(top: height * ratio, right: width * ratio, bottom: height * ratio, left: width * ratio)
          .encodeWire(w);
      return w.toBytes();
    }
    if (methodId == TvDirectConstants.methodOverscanSafeRect) {
      final r = WireReader(request);
      final ins = TvOverscanInsets.decodeWire(r);
      final width = r.readF32(), height = r.readF32();
      r.requireEnd();
      SpatialRect(x: ins.left, y: ins.top, width: width - ins.left - ins.right, height: height - ins.top - ins.bottom)
          .encodeWire(w);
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
  NvServiceRegistry.setDefaultTransport(_LocalTvTransport());
  // #region quickstart
  final tv = TvClient();

  tv.registerNodes(const [
    SpatialFocusNode(
      id: 1, rect: SpatialRect(x: 0, y: 0, width: 200, height: 120),
      groupId: 0, disabled: false, trapsFocus: false, nextUp: 0, nextDown: 0, nextLeft: 0, nextRight: 0,
    ),
    SpatialFocusNode(
      id: 2, rect: SpatialRect(x: 240, y: 0, width: 200, height: 120),
      groupId: 0, disabled: false, trapsFocus: false, nextUp: 0, nextDown: 0, nextLeft: 0, nextRight: 0,
    ),
  ]);
  assert(tv.setFocus(1));

  final outcome = tv.handleInput(const RemoteInput(action: RemoteAction.moveRight, timestampUs: 1000000, repeat: false));
  assert(outcome == const FocusOutcomeMoved(2));

  final insets = tv.overscanForViewport(960, 540, 0.05);
  final safe = tv.overscanSafeRect(insets, 960, 540);
  assert(safe.width == 864.0 && safe.height == 486.0);
  // #endregion quickstart
  print('Dart TvClient example passed: safe=${safe.width}x${safe.height}');
}
