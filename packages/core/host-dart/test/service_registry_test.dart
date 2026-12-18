import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:test/test.dart';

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

void main() {
  tearDown(() {
    NvServiceRegistry.clear();
    NvServiceRegistry.restoreDefaults();
  });

  test('lazy default provider, explicit override, clear and restoreDefaults', () {
    const svc = 0x7301;
    var calls = 0;
    NvServiceRegistry.registerDefaultProviderFactory(svc, () {
      calls += 1;
      return _StubProvider('default');
    });
    expect(calls, 0);

    final p1 = NvServiceRegistry.provider<_StubProvider>(svc);
    final p2 = NvServiceRegistry.provider<_StubProvider>(svc);
    expect(p1?.tag, 'default');
    expect(identical(p1, p2), isTrue);
    expect(calls, 1);

    NvServiceRegistry.registerProvider(svc, _StubProvider('override'));
    expect(NvServiceRegistry.provider<_StubProvider>(svc)?.tag, 'override');
    NvServiceRegistry.unregisterProvider(svc);
    expect(NvServiceRegistry.provider<_StubProvider>(svc)?.tag, 'default');

    NvServiceRegistry.clear();
    expect(NvServiceRegistry.isDefaultsCleared, isTrue);
    expect(NvServiceRegistry.provider<_StubProvider>(svc), isNull);
    NvServiceRegistry.restoreDefaults();
    expect(NvServiceRegistry.provider<_StubProvider>(svc)?.tag, 'default');
  });

  test('clearDefaultTransportIf checks identity', () {
    final txA = _StubTransport();
    final txB = _StubTransport();
    NvServiceRegistry.setDefaultTransport(txA);
    NvServiceRegistry.clearDefaultTransportIf(txB);
    expect(identical(NvServiceRegistry.defaultTransport, txA), isTrue);
    NvServiceRegistry.clearDefaultTransportIf(txA);
    expect(NvServiceRegistry.defaultTransport, isNull);
  });

  test('NvLocalEventHub replays retained events and fans out live events', () async {
    final hub = NvLocalEventHub();
    hub.emit(0x7302, 1, nvDirectEventFlagRetained, Uint8List.fromList(<int>[1, 2]));

    final seen = <List<int>>[];
    final sub = hub.events(0x7302).listen((ev) => seen.add(ev.payload.toList()));
    hub.emit(0x7302, 1, 0, Uint8List.fromList(<int>[3]));
    await Future<void>.delayed(Duration.zero);
    await sub.cancel();
    hub.emit(0x7302, 1, 0, Uint8List.fromList(<int>[4]));
    await Future<void>.delayed(Duration.zero);

    expect(seen, <List<int>>[
      <int>[1, 2],
      <int>[3],
    ]);
  });
}
