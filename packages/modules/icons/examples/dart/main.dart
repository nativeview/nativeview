import 'dart:convert';
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_icons_dart/ffi.dart';

/// Minimal wire [NvServiceTransport] for standalone execution.
/// In a NativeView app, load `IconsModule` and pass `NvRuntimeRouterTransport`.
final class _LocalIconsTransport implements NvServiceTransport {
  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    final w = WireWriter();
    switch (methodId) {
      case IconsDirectConstants.methodCreateRegistry:
        w.putU64(1);
        return w.toBytes();
      case IconsDirectConstants.methodDestroyRegistry:
        return Uint8List(0);
      case IconsDirectConstants.methodBuildPack:
        return Uint8List.fromList(const <int>[0x4E, 0x56, 0x49, 0x50]);
      case IconsDirectConstants.methodMountPack:
        const IconPackInfo(
          prefix: 'lucide',
          licenseSpdx: 'ISC',
          author: 'Lucide',
          version: '0.460.0',
          iconCount: 2,
          hasNames: true,
        ).encodeWire(w);
        return w.toBytes();
      case IconsDirectConstants.methodResolve:
        w.putBool(true);
        const ResolvedIconData(
          fullId: 'lucide:arrow-right',
          width: 24,
          height: 24,
          flags: 1,
          mirrorRtl: true,
          multicolor: false,
          svgWords: <int>[1, 2],
          inlineSvg: '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"></svg>',
        ).encodeWire(w);
        return w.toBytes();
      case IconsDirectConstants.methodSuggest:
        w.putU32(1);
        w.putStr('search');
        return w.toBytes();
      case IconsDirectConstants.methodIsDirectionalName:
        final name = utf8.decode(request);
        w.putBool(name.endsWith('-right') || name.endsWith('-left'));
        return w.toBytes();
      default:
        throw DirectException(ModStatus.unsupported.code, 'unknown method');
    }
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
  NvServiceRegistry.setDefaultTransport(_LocalIconsTransport());
  // #region quickstart
  final icons = IconsClient();

  final pack = icons.buildPack(
    const IconPackBuildInput(
      prefix: 'lucide',
      licenseSpdx: 'ISC',
      author: 'Lucide',
      version: '0.460.0',
      includeNames: true,
      icons: <IconSourceEntry>[
        IconSourceEntry(
          name: 'arrow-right',
          svgMarkup: '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M5 12h14"/></svg>',
          flags: 1,
        ),
      ],
    ),
  );

  final registry = icons.createRegistry();
  try {
    final mounted = icons.mountPack(registry, pack);
    assert(mounted.prefix == 'lucide');

    final resolved = icons.resolve(registry, 'lucide:arrow-right', 24, 24, 0x38BDF8FF);
    assert(resolved != null && resolved.mirrorRtl);

    final suggestions = icons.suggest(registry, 'lucide', 'serch', 3);
    assert(suggestions.isNotEmpty);
    assert(icons.isDirectionalName('arrow-right'));
  } finally {
    registry.close();
  }
  // #endregion quickstart
  print('Dart IconsClient example passed');
}
