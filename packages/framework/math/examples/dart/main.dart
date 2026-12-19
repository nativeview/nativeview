import 'dart:convert';
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_math_dart/ffi.dart';

/// Minimal wire [NvServiceTransport] for standalone Dart execution.
/// In an app, load `MathModule.load(path)` and pass `NvRuntimeRouterTransport` or `MathClient.resolve`.
final class _LocalMathTransport implements NvServiceTransport {
  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    if (serviceId != MathDirectConstants.serviceId) {
      throw DirectException(ModStatus.unsupported.code, 'unknown service');
    }
    final w = WireWriter();
    if (methodId == MathDirectConstants.methodTexToSvg) {
      final r = WireReader(request);
      r.readStr();
      final cfg = MathSvgConfig.decodeWire(r);
      r.requireEnd();
      RenderedMathSvg(
        svg: '<svg xmlns="http://www.w3.org/2000/svg"><title>quadratic</title></svg>',
        width: cfg.fontSize * 6 + cfg.padding * 2,
        height: cfg.fontSize * 2 + cfg.padding * 2,
        baseline: cfg.fontSize * 1.2 + cfg.padding,
        spoken: 'x equals fraction minus b plus or minus square root of b squared minus 4 a c over 2 a',
        diagnostics: const <MathDiagnostic>[],
      ).encodeWire(w);
      return w.toBytes();
    }
    if (methodId == MathDirectConstants.methodTexToSpokenText) {
      return Uint8List.fromList(utf8.encode(
        'x equals fraction minus b plus or minus square root of b squared minus 4 a c over 2 a',
      ));
    }
    if (methodId == MathDirectConstants.methodValidateTex) {
      w.putU32(0);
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
  NvServiceRegistry.setDefaultTransport(_LocalMathTransport());
  // #region quickstart
  final math = MathClient();

  const tex = r'x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}';
  final diagnostics = math.validateTex(tex);
  assert(diagnostics.isEmpty);

  const config = MathSvgConfig(
    display: MathDisplayMode.display,
    fontSize: 20.0,
    color: '#1e293b',
    padding: 4.0,
  );
  final rendered = math.texToSvg(tex, config);
  assert(rendered.svg.startsWith('<svg ') && rendered.width > 0 && rendered.height > 0);

  final spoken = math.texToSpokenText(tex);
  assert(spoken.contains('square root of'));
  // #endregion quickstart
  print('Dart MathClient example passed: ${rendered.width}x${rendered.height}');
}
