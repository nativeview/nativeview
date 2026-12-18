import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_system_env_dart/nativeview_system_env_dart.dart';
import 'package:test/test.dart';

/// In-memory wire-level [NvServiceTransport] supporting retained caching, multi-subscriber fan-out,
/// pause/resume backpressure, and cancel accounting.
final class _MemorySystemEnvTransport implements NvServiceTransport {
  RawThemeSnapshot theme = const RawThemeSnapshot(
    colorScheme: RawColorScheme.dark,
    contrast: RawContrastLevel.high,
    reducedMotion: true,
    reducedTransparency: false,
    accentRgba: 0x007AFFFF,
    fontScaleX1000: 1250,
    scaleFactorX100: 200,
  );
  LocaleSnapshot locale = const LocaleSnapshot(
    tag: 'es-ES',
    language: 'es',
    region: 'ES',
    textDirection: TextDirection.ltr,
    uses24hClock: true,
    timezone: 'Europe/Madrid',
  );

  final List<StreamController<NvRawHostEvent>> _subs = <StreamController<NvRawHostEvent>>[];
  final Map<int, NvRawHostEvent> _retained = <int, NvRawHostEvent>{};
  int cancelCount = 0;

  int get activeSubscribers => _subs.length;

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    if (serviceId != SystemEnvDirectConstants.serviceId) {
      throw DirectException(ModStatus.unsupported.code, 'unknown service');
    }
    final w = WireWriter();
    switch (methodId) {
      case SystemEnvDirectConstants.methodGetTheme:
        theme.encodeWire(w);
      case SystemEnvDirectConstants.methodGetLocale:
        locale.encodeWire(w);
      default:
        throw DirectException(ModStatus.unsupported.code, 'unknown method');
    }
    return w.toBytes();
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
  Stream<NvRawHostEvent> events(int serviceId) {
    late final StreamController<NvRawHostEvent> ctrl;
    ctrl = StreamController<NvRawHostEvent>(
      onListen: () {
        if (serviceId != SystemEnvDirectConstants.serviceId) return;
        _subs.add(ctrl);
        for (final ev in _retained.values) {
          if (!ctrl.isClosed) ctrl.add(ev);
        }
      },
      onCancel: () {
        if (_subs.remove(ctrl)) {
          cancelCount += 1;
        }
      },
    );
    return ctrl.stream;
  }

  void emitRaw(int eventId, Uint8List payload, {bool retained = true}) {
    final flags = retained ? nvDirectEventFlagRetained : 0;
    final ev = NvRawHostEvent(
      serviceId: SystemEnvDirectConstants.serviceId,
      eventId: eventId,
      flags: flags,
      payload: payload,
    );
    if (retained) {
      _retained[eventId] = ev;
    }
    for (final ctrl in List<StreamController<NvRawHostEvent>>.of(_subs)) {
      if (!ctrl.isClosed) ctrl.add(ev);
    }
  }

  void emitTheme(RawThemeSnapshot snap, {bool retained = true}) {
    emitRaw(
      SystemEnvDirectConstants.eventThemeChanged,
      SystemEnvThemeChangedEvent(snapshot: snap).encodeWire(),
      retained: retained,
    );
  }

  void emitLocale(LocaleSnapshot loc, {bool retained = true}) {
    emitRaw(
      SystemEnvDirectConstants.eventLocaleChanged,
      SystemEnvLocaleChangedEvent(locale: loc).encodeWire(),
      retained: retained,
    );
  }

  Future<void> closeAll() async {
    for (final ctrl in List<StreamController<NvRawHostEvent>>.of(_subs)) {
      await ctrl.close();
    }
    _subs.clear();
  }
}

void main() {
  test('DartSystemEnvHost.toClient() reads theme & locale in process (zero FFI hop)', () {
    final host = DartSystemEnvHost(
      provider: const PlatformSystemEnvProvider(
        colorScheme: RawColorScheme.dark,
        contrast: RawContrastLevel.high,
        reducedMotion: true,
        fontScale: 1.25,
        scaleFactor: 2.0,
        uses24hClock: true,
      ),
    );
    final client = host.toClient();

    final theme = client.getTheme();
    expect(theme.colorScheme, RawColorScheme.dark);
    expect(theme.contrast, RawContrastLevel.high);
    expect(theme.reducedMotion, isTrue);
    expect(theme.fontScaleX1000, 1250);
    expect(theme.scaleFactorX100, 200);

    final locale = client.getLocale();
    expect(locale.language, isNotEmpty);
    expect(locale.uses24hClock, isTrue);
  });

  test('SystemEnvClient Stream supports multi-subscriber, pause/resume buffering, cancel, and malformed resilience', () async {
    final tx = _MemorySystemEnvTransport();
    final client = SystemEnvClient.transport(tx);

    expect(client.getTheme().colorScheme, RawColorScheme.dark);
    expect(client.getLocale().tag, 'es-ES');

    // Seed retained theme snapshot before listening.
    const seeded = RawThemeSnapshot(
      colorScheme: RawColorScheme.dark,
      contrast: RawContrastLevel.standard,
      reducedMotion: false,
      reducedTransparency: false,
      accentRgba: 0x112233FF,
      fontScaleX1000: 1100,
      scaleFactorX100: 200,
    );
    tx.emitTheme(seeded);

    final seenA = <RawThemeSnapshot>[];
    final seenB = <RawThemeSnapshot>[];
    final seenLoc = <LocaleSnapshot>[];

    final subA = client.themeChanged.listen((e) => seenA.add(e.snapshot));
    final subB = client.themeChanged.listen((e) => seenB.add(e.snapshot));
    final subLoc = client.localeChanged.listen((e) => seenLoc.add(e.locale));

    expect(tx.activeSubscribers, 3);
    await Future<void>.delayed(Duration.zero);
    expect(seenA.map((t) => t.accentRgba), <int>[0x112233FF]);
    expect(seenB.map((t) => t.accentRgba), <int>[0x112233FF]);

    // Pause subB (backpressure), emit malformed frame + 3 valid events + 1 locale event.
    subB.pause();
    tx.emitRaw(SystemEnvDirectConstants.eventThemeChanged, Uint8List.fromList(<int>[99, 0]), retained: false);
    for (var i = 1; i <= 3; i++) {
      tx.emitTheme(
        RawThemeSnapshot(
          colorScheme: i.isOdd ? RawColorScheme.light : RawColorScheme.dark,
          contrast: RawContrastLevel.standard,
          reducedMotion: false,
          reducedTransparency: false,
          accentRgba: 0x007AFFFF,
          fontScaleX1000: 1000 + i * 100,
          scaleFactorX100: 200,
        ),
        retained: false,
      );
    }
    tx.emitLocale(
      const LocaleSnapshot(
        tag: 'ar-EG',
        language: 'ar',
        region: 'EG',
        textDirection: TextDirection.rtl,
        uses24hClock: true,
        timezone: 'Africa/Cairo',
      ),
    );

    await Future<void>.delayed(Duration.zero);
    // subA drained all 3 new events immediately; paused subB still buffered them.
    expect(seenA.map((t) => t.fontScaleX1000), <int>[1100, 1100, 1200, 1300]);
    expect(seenB.length, 1);
    expect(seenLoc.map((l) => l.tag), <String>['ar-EG']);

    // Cancel subA, resume subB -> subB drains every buffered event in FIFO order.
    await subA.cancel();
    expect(tx.activeSubscribers, 2);
    subB.resume();
    await Future<void>.delayed(Duration.zero);
    expect(seenB.map((t) => t.fontScaleX1000), <int>[1100, 1100, 1200, 1300]);

    // Further event reaches subB only (not cancelled subA).
    tx.emitTheme(
      const RawThemeSnapshot(
        colorScheme: RawColorScheme.unspecified,
        contrast: RawContrastLevel.high,
        reducedMotion: true,
        reducedTransparency: true,
        accentRgba: 0xAABBCCFF,
        fontScaleX1000: 1500,
        scaleFactorX100: 300,
      ),
      retained: false,
    );
    await Future<void>.delayed(Duration.zero);
    expect(seenA.length, 4);
    expect(seenB.length, 5);
    expect(seenB.last.fontScaleX1000, 1500);

    await subB.cancel();
    await subLoc.cancel();
    expect(tx.activeSubscribers, 0);
    expect(tx.cancelCount, 3);
    await tx.closeAll();
  });

  test('SystemEnvClient delivers events across live libnv_runtime NvRuntimeRouterTransport', () async {
    final libPath = Platform.environment['NV_RUNTIME_LIB'];
    if (libPath == null || libPath.isEmpty || !File(libPath).existsSync()) {
      markTestSkipped('NV_RUNTIME_LIB unset: build `nativeview-runtime-cdylib` and export NV_RUNTIME_LIB');
      return;
    }

    final api = RuntimeApi.open(libPath);
    final session = RuntimeSession(api);
    final transport = session.routerTransport();
    final client = SystemEnvClient.transport(transport);

    try {
      final seenTheme1 = <RawThemeSnapshot>[];
      final seenTheme2 = <RawThemeSnapshot>[];
      final seenLocale = <LocaleSnapshot>[];

      final sub1 = client.themeChanged.listen((e) => seenTheme1.add(e.snapshot));
      final sub2 = client.themeChanged.listen((e) => seenTheme2.add(e.snapshot));
      final subLoc = client.localeChanged.listen((e) => seenLocale.add(e.locale));

      const t1 = RawThemeSnapshot(
        colorScheme: RawColorScheme.dark,
        contrast: RawContrastLevel.high,
        reducedMotion: true,
        reducedTransparency: false,
        accentRgba: 0x336699FF,
        fontScaleX1000: 1300,
        scaleFactorX100: 200,
      );
      const t2 = RawThemeSnapshot(
        colorScheme: RawColorScheme.light,
        contrast: RawContrastLevel.standard,
        reducedMotion: false,
        reducedTransparency: false,
        accentRgba: 0x007AFFFF,
        fontScaleX1000: 1000,
        scaleFactorX100: 200,
      );
      const loc = LocaleSnapshot(
        tag: 'de-DE',
        language: 'de',
        region: 'DE',
        textDirection: TextDirection.ltr,
        uses24hClock: true,
        timezone: 'Europe/Berlin',
      );

      // Push real wire-encoded events through `libnv_runtime` -> `NativeCallable.isolateLocal` ->
      // `NvRuntimeRouterTransport` -> `SystemEnvClient` Dart Streams.
      session.pushHostEvent(
        SystemEnvDirectConstants.serviceId,
        SystemEnvDirectConstants.eventThemeChanged,
        const SystemEnvThemeChangedEvent(snapshot: t1).encodeWire(),
      );
      session.pushHostEvent(
        SystemEnvDirectConstants.serviceId,
        SystemEnvDirectConstants.eventLocaleChanged,
        const SystemEnvLocaleChangedEvent(locale: loc).encodeWire(),
      );
      await Future<void>.delayed(Duration.zero);

      expect(seenTheme1.length, 1);
      expect(seenTheme1[0].colorScheme, RawColorScheme.dark);
      expect(seenTheme1[0].accentRgba, 0x336699FF);
      expect(seenTheme2.length, 1);
      expect(seenTheme2[0].fontScaleX1000, 1300);
      expect(seenLocale.length, 1);
      expect(seenLocale[0].tag, 'de-DE');
      expect(seenLocale[0].timezone, 'Europe/Berlin');

      // Cancel sub1; verify sub2 still receives the next pushed event.
      await sub1.cancel();
      session.pushHostEvent(
        SystemEnvDirectConstants.serviceId,
        SystemEnvDirectConstants.eventThemeChanged,
        const SystemEnvThemeChangedEvent(snapshot: t2).encodeWire(),
      );
      await Future<void>.delayed(Duration.zero);
      expect(seenTheme1.length, 1);
      expect(seenTheme2.length, 2);
      expect(seenTheme2[1].colorScheme, RawColorScheme.light);

      await sub2.cancel();
      await subLoc.cancel();

      // In-process client with optional live event transport supports both direct reads and live streams.
      final inProcHost = DartSystemEnvHost(
        provider: const PlatformSystemEnvProvider(
          colorScheme: RawColorScheme.dark,
          fontScale: 1.5,
          scaleFactor: 2.0,
        ),
      );
      final hybridClient = inProcHost.toClient(events: transport);
      expect(hybridClient.getTheme().fontScaleX1000, 1500);
      final hybridSeen = <RawThemeSnapshot>[];
      final hybridSub = hybridClient.themeChanged.listen((e) => hybridSeen.add(e.snapshot));
      session.pushHostEvent(
        SystemEnvDirectConstants.serviceId,
        SystemEnvDirectConstants.eventThemeChanged,
        const SystemEnvThemeChangedEvent(snapshot: t1).encodeWire(),
      );
      await Future<void>.delayed(Duration.zero);
      expect(hybridSeen.length, 1);
      await hybridSub.cancel();

      // Rapid subscribe/cancel + live push stress loop across live libnv_runtime.
      var stressHits = 0;
      for (var i = 0; i < 60; i++) {
        final s = client.themeChanged.listen((_) => stressHits += 1);
        session.pushHostEvent(
          SystemEnvDirectConstants.serviceId,
          SystemEnvDirectConstants.eventThemeChanged,
          const SystemEnvThemeChangedEvent(snapshot: t1).encodeWire(),
        );
        await Future<void>.delayed(Duration.zero);
        await s.cancel();
      }
      expect(stressHits, greaterThanOrEqualTo(60));
    } finally {
      transport.dispose();
      session.dispose();
    }
  });
}
