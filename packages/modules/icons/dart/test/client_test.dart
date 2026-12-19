import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_icons_dart/ffi.dart';
import 'package:test/test.dart';

const _searchSvg =
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/></svg>';
const _arrowSvg =
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M5 12h14"/><path d="m12 5 7 7-7 7"/></svg>';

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

void _verifyClient(IconsClient client) {
  final pack = client.buildPack(
    const IconPackBuildInput(
      prefix: 'lucide',
      licenseSpdx: 'ISC',
      author: 'Lucide Contributors',
      version: '0.460.0',
      includeNames: true,
      icons: <IconSourceEntry>[
        IconSourceEntry(name: 'search', svgMarkup: _searchSvg, flags: 0),
        IconSourceEntry(name: 'arrow-right', svgMarkup: _arrowSvg, flags: 1),
      ],
    ),
  );
  expect(pack.length, greaterThan(56));

  final info = client.inspectPack(pack);
  expect(info.prefix, 'lucide');
  expect(info.iconCount, 2);
  expect(info.hasNames, isTrue);

  final reg = client.createRegistry();
  try {
    final mounted = client.mountPack(reg, pack);
    expect(mounted.prefix, 'lucide');

    final names = List<String>.from(client.listPackNames(reg, 'lucide'))..sort();
    expect(names, <String>['arrow-right', 'search']);

    expect(client.suggest(reg, 'lucide', 'serch', 3), <String>['search']);

    final resolved = client.resolve(reg, 'lucide:arrow-right', 24, 24, 0x38BDF8FF);
    expect(resolved, isNotNull);
    expect(resolved!.mirrorRtl, isTrue);
    expect(resolved.svgWords, isNotEmpty);
    expect(resolved.inlineSvg, contains('#38bdf8'));

    expect(client.resolve(reg, 'lucide:missing', 24, 24, null), isNull);
    expect(client.isDirectionalName('chevron-right'), isTrue);
    expect(client.isDirectionalName('search'), isFalse);

    final parts = client.splitId('lucide:search');
    expect(parts, isNotNull);
    expect(parts!.prefix, 'lucide');
    expect(parts.name, 'search');
    expect(client.splitId('../bad:id'), isNull);

    expect(client.trimMemory(reg, MemoryPressure.moderate), 0);
    expect(client.trimMemory(reg, MemoryPressure.critical), 1);
    expect(client.unmountPack(reg, 'lucide'), isFalse);

    client.mountPack(reg, pack);
    expect(client.unmountPack(reg, 'lucide'), isTrue);
  } finally {
    reg.close();
  }

  expect(
    () => reg.close(),
    throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.nullHandle.code)),
  );
  expect(
    () => client.listPackNames(reg, 'lucide'),
    throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.nullHandle.code)),
  );
  expect(
    () => client.inspectPack(Uint8List.fromList(const <int>[1, 2, 3, 4])),
    throwsA(isA<DirectException>()),
  );
}

void main() {
  final repoRoot = _findRepoRoot();
  final rtPath = Platform.environment['NV_RUNTIME_LIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nv_runtime')}' : null);
  final modPath = Platform.environment['NV_ICONS_DYLIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nativeview_icons')}' : null);
  final liveReady =
      rtPath != null && File(rtPath).existsSync() && modPath != null && File(modPath).existsSync();

  test(
    'IconsClient executes live Rust DirectIconsEngine via both NvRuntimeRouterTransport and direct FFI',
    () {
      final api = RuntimeApi.open(rtPath!);
      final iconsMod = IconsModule.load(modPath!);
      final session = RuntimeSession(api, width: 390, height: 844, scaleFactor: 2);
      final router = NvRuntimeRouterTransport(api, session.rawHandle);
      final routedClient = IconsClient.transport(router);
      final directClient = IconsClient.resolve(iconsMod.library);

      try {
        _verifyClient(routedClient);
        _verifyClient(directClient);

        expect(
          () => router.invokeSync(
            IconsDirectConstants.serviceId,
            9999,
            Uint8List(0),
          ),
          throwsA(isA<DirectException>()),
        );
      } finally {
        directClient.dispose();
        router.dispose();
        iconsMod.unregister();
        session.dispose();
      }
    },
    skip: liveReady
        ? false
        : 'run `cargo xtask module build icons` to run live libnv_runtime IconsClient test',
  );
}
