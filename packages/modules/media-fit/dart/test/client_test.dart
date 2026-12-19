import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_media_fit_dart/ffi.dart';
import 'package:test/test.dart';

String? _findRepoRoot() {
  final envRoot = Platform.environment['NV_REPO_ROOT'];
  if (envRoot != null && envRoot.isNotEmpty && File('$envRoot/Cargo.lock').existsSync()) {
    return envRoot;
  }
  for (var dir = Directory.current.absolute; dir.parent.path != dir.path; dir = dir.parent) {
    if (File('${dir.path}/Cargo.lock').existsSync()) {
      return dir.path;
    }
  }
  return null;
}

String _dylibName(String stem) =>
    Platform.isWindows ? '$stem.dll' : Platform.isMacOS ? 'lib$stem.dylib' : 'lib$stem.so';

Framing _plainFraming(ImageFit fit) => Framing(
      fit: fit,
      position: const ObjectPosition(x: 0.5, y: 0.5),
      viewBox: const ViewBox(x: 0.0, y: 0.0, w: 1.0, h: 1.0),
    );

void _verifyClient(MediaFitClient client) {
  final cover = client.computePlacement(0, 0, 100, 100, 200, 100, _plainFraming(ImageFit.cover));
  expect(cover, isNotNull);
  expect(cover!.srcX, closeTo(50.0, 1e-4));
  expect(cover.srcW, closeTo(100.0, 1e-4));
  expect(cover.dstW, closeTo(100.0, 1e-4));
  expect(cover.dstH, closeTo(100.0, 1e-4));

  const cropFraming = Framing(
    fit: ImageFit.contain,
    position: ObjectPosition(x: 0.5, y: 0.0),
    viewBox: ViewBox(x: 0.0, y: 0.0, w: 0.5, h: 0.5),
  );
  final cropped = client.computePlacement(0, 0, 100, 100, 200, 100, cropFraming);
  expect(cropped, isNotNull);
  expect(cropped!.srcW, closeTo(100.0, 1e-4));
  expect(cropped.srcH, closeTo(50.0, 1e-4));
  expect(cropped.dstY, closeTo(0.0, 1e-4));
  expect(cropped.dstH, closeTo(50.0, 1e-4));

  expect(client.computePlacement(0, 0, 0, 100, 200, 100, _plainFraming(ImageFit.cover)), isNull);

  final scaled =
      client.computePlacementScaled(0, 0, 100, 100, 400, 200, 200, 100, _plainFraming(ImageFit.cover));
  expect(scaled, isNotNull);
  expect(scaled!.srcX, closeTo(50.0, 1e-4));
  expect(scaled.srcW, closeTo(100.0, 1e-4));

  final dims = client.computeScaledDimensions(4000, 2000, 512);
  expect(dims.width, 512);
  expect(dims.height, 256);

  expect(client.resolveSamplingMode(ImageSampling.auto, false, true), ResolvedSampling.trilinear);
  expect(client.resolveSamplingMode(ImageSampling.high, false, false), ResolvedSampling.cubic);

  final flags = client.computeMatrixSamplingFlags(1, 0, 0, 1, 0, 0, 1, 64, 64, 64, 64, true);
  expect(flags.isExact, isTrue);
  expect(flags.isMinifying, isFalse);

  expect(client.parseImageFit('  SCALE-DOWN '), ImageFit.scaleDown);
  expect(client.parseImageFit('unknown'), isNull);
  expect(client.parseImageSampling('pixelated'), ImageSampling.nearest);
  expect(client.parseImageSampling('bogus'), isNull);
}

void main() {
  final repoRoot = _findRepoRoot();
  final rtPath = Platform.environment['NV_RUNTIME_LIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nv_runtime')}' : null);
  final modPath = Platform.environment['NV_MEDIA_FIT_DYLIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nativeview_media_fit')}' : null);
  final liveReady =
      rtPath != null && File(rtPath).existsSync() && modPath != null && File(modPath).existsSync();

  test(
    'MediaFitClient executes live Rust DirectMediaFitEngine via both NvRuntimeRouterTransport and direct FFI',
    () {
      final api = RuntimeApi.open(rtPath!);
      final mediaFitMod = MediaFitModule.load(modPath!);
      final session = RuntimeSession(api, width: 390, height: 844, scaleFactor: 2);
      final router = NvRuntimeRouterTransport(api, session.rawHandle);
      final routedClient = MediaFitClient.transport(router);
      final directClient = MediaFitClient.resolve(mediaFitMod.library);

      try {
        _verifyClient(routedClient);
        _verifyClient(directClient);

        // Malformed wire payload rejected by Rust dispatcher.
        expect(
          () => router.invokeSync(
            MediaFitDirectConstants.serviceId,
            MediaFitDirectConstants.methodComputePlacement,
            Uint8List.fromList(const <int>[1, 2, 3]),
          ),
          throwsA(isA<DirectException>()),
        );
      } finally {
        directClient.dispose();
        router.dispose();
        mediaFitMod.unregister();
        session.dispose();
      }
    },
    skip: liveReady
        ? false
        : 'run `cargo xtask module build media-fit` to run live libnv_runtime MediaFitClient test',
  );
}
