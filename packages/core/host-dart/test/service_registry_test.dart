// Dart VM entry: `dart run --enable-asserts test/service_registry_test.dart` (zero `package:test` dep).
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';

import 'src/check.dart';

final class _StubProvider {
  _StubProvider(this.tag);
  final String tag;
}

final class _StubTransport implements NvServiceTransport {
  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) => Uint8List(0);
  @override
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    NvCancelToken? cancelToken,
  }) async =>
      Uint8List(0);
  @override
  Stream<NvRawHostEvent> events(int serviceId) => const Stream<NvRawHostEvent>.empty();
}

void _resetRegistry() {
  NvServiceRegistry.clear();
  NvServiceRegistry.restoreDefaults();
}

Future<void> main() async {
  final c = Check();

  // 1. Lazy default provider, explicit override, clear, and restoreDefaults.
  try {
    const svc = 0x7301;
    var calls = 0;
    NvServiceRegistry.registerDefaultProviderFactory(svc, () {
      calls += 1;
      return _StubProvider('default');
    });
    c.eq(calls, 0, 'default provider factory is lazy');

    final p1 = NvServiceRegistry.provider<_StubProvider>(svc);
    final p2 = NvServiceRegistry.provider<_StubProvider>(svc);
    c.eq(p1?.tag, 'default', 'default provider instantiated');
    c.that(identical(p1, p2), 'default provider cached across lookups');
    c.eq(calls, 1, 'default provider factory called once');

    NvServiceRegistry.registerProvider(svc, _StubProvider('override'));
    c.eq(NvServiceRegistry.provider<_StubProvider>(svc)?.tag, 'override', 'explicit override wins');
    NvServiceRegistry.unregisterProvider(svc);
    c.eq(NvServiceRegistry.provider<_StubProvider>(svc)?.tag, 'default', 'unregister falls back to default');

    NvServiceRegistry.clear();
    c.that(NvServiceRegistry.isDefaultsCleared, 'clear marks defaults cleared');
    c.eq(NvServiceRegistry.provider<_StubProvider>(svc), null, 'cleared registry returns null');
    NvServiceRegistry.restoreDefaults();
    c.eq(NvServiceRegistry.provider<_StubProvider>(svc)?.tag, 'default', 'restoreDefaults re-enables default');
  } finally {
    _resetRegistry();
  }

  // 2. clearDefaultTransportIf checks identity.
  try {
    final txA = _StubTransport();
    final txB = _StubTransport();
    NvServiceRegistry.setDefaultTransport(txA);
    NvServiceRegistry.clearDefaultTransportIf(txB);
    c.that(identical(NvServiceRegistry.defaultTransport, txA), 'mismatched identity keeps defaultTransport');
    NvServiceRegistry.clearDefaultTransportIf(txA);
    c.eq(NvServiceRegistry.defaultTransport, null, 'matching identity clears defaultTransport');
  } finally {
    _resetRegistry();
  }

  // 3. NvLocalEventHub replays retained events and fans out live events.
  final hub = NvLocalEventHub();
  hub.emit(0x7302, 1, nvDirectEventFlagRetained, Uint8List.fromList(<int>[1, 2]));

  final seen = <List<int>>[];
  final sub = hub.events(0x7302).listen((ev) => seen.add(ev.payload.toList()));
  hub.emit(0x7302, 1, 0, Uint8List.fromList(<int>[3]));
  await Future<void>.delayed(Duration.zero);
  await sub.cancel();
  hub.emit(0x7302, 1, 0, Uint8List.fromList(<int>[4]));
  await Future<void>.delayed(Duration.zero);

  c.eq(seen.length, 2, 'NvLocalEventHub delivered retained + live before cancel');
  if (seen.length == 2) {
    c.listEq(seen[0], <int>[1, 2], 'retained payload replayed first');
    c.listEq(seen[1], <int>[3], 'live payload delivered before cancel');
  }

  c.failures.forEach(stderr.writeln);
  stdout.writeln('nativeview_host service registry: ${c.passed} checks passed, ${c.failed} failed');
  if (c.failed != 0) {
    exitCode = 1;
  }
}
