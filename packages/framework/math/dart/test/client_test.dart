import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_math_dart/ffi.dart';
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

void _verifyClient(MathClient client) {
  const cfg = MathSvgConfig(
    display: MathDisplayMode.display,
    fontSize: 20.0,
    color: '#1e293b',
    padding: 4.0,
  );
  final rendered = client.texToSvg(r'x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}', cfg);
  expect(rendered.svg, startsWith('<svg '));
  expect(rendered.svg, endsWith('</svg>'));
  expect(rendered.width, greaterThan(0.0));
  expect(rendered.height, greaterThan(0.0));
  expect(rendered.baseline, greaterThan(0.0));
  expect(rendered.spoken, contains('square root of'));
  expect(rendered.diagnostics, isEmpty);

  const inlineCfg = MathSvgConfig(
    display: MathDisplayMode.inline,
    fontSize: 20.0,
    color: 'currentColor',
    padding: 2.0,
  );
  final inlineSvg = client.texToSvg(r'\frac{a}{b}', inlineCfg);
  final displaySvg = client.texToSvg(r'\frac{a}{b}', cfg);
  expect(inlineSvg.height, lessThanOrEqualTo(displaySvg.height));

  final spoken = client.texToSpokenText(r'e^{i\pi} + 1 = 0');
  expect(spoken, contains('pi'));

  expect(client.validateTex(r'\sum_{i=1}^{n} i^2'), isEmpty);
  final badDiags = client.validateTex(r'\frac{1');
  expect(badDiags, isNotEmpty);
}

void main() {
  final repoRoot = _findRepoRoot();
  final rtPath = Platform.environment['NV_RUNTIME_LIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nv_runtime')}' : null);
  final modPath = Platform.environment['NV_MATH_LIB'] ??
      Platform.environment['NV_MATH_DYLIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nativeview_math')}' : null);
  final liveReady =
      rtPath != null && File(rtPath).existsSync() && modPath != null && File(modPath).existsSync();

  test(
    'MathClient executes live Rust DirectMathEngine via both NvRuntimeRouterTransport and direct FFI',
    () {
      final api = RuntimeApi.open(rtPath!);
      final mathMod = MathModule.load(modPath!);
      final session = RuntimeSession(api, width: 390, height: 844, scaleFactor: 2);
      final router = NvRuntimeRouterTransport(api, session.rawHandle);
      final routedClient = MathClient.transport(router);
      final directClient = MathClient.resolve(mathMod.library);

      try {
        _verifyClient(routedClient);
        _verifyClient(directClient);

        expect(
          () => router.invokeSync(
            MathDirectConstants.serviceId,
            MathDirectConstants.methodTexToSvg,
            Uint8List.fromList(const <int>[0xFF, 0xFF]),
          ),
          throwsA(isA<DirectException>()),
        );
      } finally {
        directClient.dispose();
        router.dispose();
        mathMod.unregister();
        session.dispose();
      }
    },
    skip: liveReady
        ? false
        : 'run `cargo xtask module build math` to run live libnv_runtime MathClient test',
  );
}
