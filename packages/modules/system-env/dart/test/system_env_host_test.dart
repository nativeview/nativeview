import 'dart:ffi' as ffi;
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_host/nv_host_ffi.dart';
import 'package:nativeview_system_env_dart/nativeview_system_env_dart.dart';
import 'package:test/test.dart';

final class _MutableEnvProvider implements SystemEnvSnapshotProvider {
  RawThemeSnapshot theme = const RawThemeSnapshot(
    colorScheme: RawColorScheme.dark,
    contrast: RawContrastLevel.high,
    reducedMotion: true,
    reducedTransparency: false,
    accentRgba: 0x112233FF,
    fontScaleX1000: 1250,
    scaleFactorX100: 200,
  );
  LocaleSnapshot locale = const LocaleSnapshot(
    tag: 'ar-EG',
    language: 'ar',
    region: 'EG',
    textDirection: TextDirection.rtl,
    uses24hClock: true,
    timezone: 'Africa/Cairo',
  );

  @override
  RawThemeSnapshot readTheme() => theme;

  @override
  LocaleSnapshot readLocale() => locale;
}

typedef _GetThemeDart = int Function(ffi.Pointer<ffi.Void>, NvSurfaceToken, ffi.Pointer<NvHybridRawThemeSnapshot>);
typedef _GetLocaleDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  ffi.Pointer<ffi.NativeFunction<NvBytesSinkNative>>,
  ffi.Pointer<ffi.Void>,
);

void main() {
  test('parsePlatformLocale handles POSIX, BCP-47, RTL, and clamping helpers', () {
    final us = parsePlatformLocale('en_US.UTF-8', uses24hClock: false, timezone: 'UTC');
    expect(us.tag, 'en-US');
    expect(us.language, 'en');
    expect(us.region, 'US');
    expect(us.textDirection, TextDirection.ltr);
    expect(us.uses24hClock, isFalse);
    expect(us.timezone, 'UTC');

    final ar = parsePlatformLocale('ar_EG@calendar=gregorian', uses24hClock: true, timezone: 'Africa/Cairo');
    expect(ar.language, 'ar');
    expect(ar.region, 'EG');
    expect(ar.textDirection, TextDirection.rtl);

    final cLocale = parsePlatformLocale('C', timezone: 'UTC');
    expect(cLocale.tag, 'en-US');

    final extU = parsePlatformLocale('en-u-ca-gregory', timezone: 'UTC');
    expect(extU.language, 'en');
    expect(extU.region, '');
    expect(extU.tag, 'en-u-ca-gregory');

    final privX = parsePlatformLocale('en-x-us', timezone: 'UTC');
    expect(privX.language, 'en');
    expect(privX.region, '');

    final zhTwExt = parsePlatformLocale('zh-Hant-TW-u-ca-roc', timezone: 'UTC');
    expect(zhTwExt.language, 'zh');
    expect(zhTwExt.region, 'TW');

    final esLatam = parsePlatformLocale('es-419-u-nu-latn', timezone: 'UTC');
    expect(esLatam.language, 'es');
    expect(esLatam.region, '419');

    final dashOnly = parsePlatformLocale('---', timezone: 'UTC');
    expect(dashOnly.tag, 'en-US');
    expect(dashOnly.language, 'en');
    expect(dashOnly.region, 'US');

    expect(clampFontScaleX1000(double.nan), 1000);
    expect(clampFontScaleX1000(0.1), 500);
    expect(clampFontScaleX1000(9.0), 3500);
    expect(clampScaleFactorX100(-1.0), 100);
    expect(clampScaleFactorX100(2.5), 250);
    expect(packAccentRgba(0x12, 0x34, 0x56, 0xFF), 0x123456FF);
  });

  test('SystemEnvHostRegistration FFI thunks and retained theme/locale event emission', () {
    final provider = _MutableEnvProvider();
    final host = DartSystemEnvHost(provider: provider);
    final reg = SystemEnvHostRegistration(host);

    final events = <(int, int, Uint8List)>[];
    final sinkCallable = ffi.NativeCallable<NvDirectEventSinkNative>.isolateLocal(
      (
        ffi.Pointer<ffi.Void> _,
        NvSurfaceToken target,
        int serviceId,
        int eventId,
        int flags,
        ffi.Pointer<ffi.Uint8> ptr,
        int len,
      ) {
        expect(serviceId, SystemEnvHostRegistration.serviceId);
        expect(flags & nvDirectEventFlagRetained, nvDirectEventFlagRetained);
        events.add((eventId, target.surfaceId, directTryReadBorrowedBytes(ptr, len) ?? Uint8List(0)));
        return ModStatus.ok.code;
      },
      exceptionalReturn: -8,
    );

    try {
      // Attaching sink seeds both retained theme_changed (1) and locale_changed (2).
      final sink = ffi.Struct.create<NvDirectEventSink>()
        ..sinkCtx = ffi.nullptr
        ..emitFn = sinkCallable.nativeFunction;
      expect(host.attachEventSink(sink), ModStatus.ok.code);
      expect(events.length, 2);
      final seededTheme = SystemEnvThemeChangedEvent.decodeWire(events[0].$3).snapshot;
      expect(seededTheme.colorScheme, RawColorScheme.dark);
      expect(seededTheme.contrast, RawContrastLevel.high);
      expect(seededTheme.reducedMotion, isTrue);
      expect(seededTheme.accentRgba, 0x112233FF);
      final seededLocale = SystemEnvLocaleChangedEvent.decodeWire(events[1].$3).locale;
      expect(seededLocale.tag, 'ar-EG');
      expect(seededLocale.textDirection, TextDirection.rtl);

      // Verify C-ABI thunks directly.
      final ops = reg.opsPointer.ref;
      final themeFn = ops.getTheme.asFunction<_GetThemeDart>();
      final localeFn = ops.getLocale.asFunction<_GetLocaleDart>();
      final surface = nvSurfaceToken(surfaceId: 6, reloadGen: 1);

      HybridArena.using<void>((arena) {
        final outTheme = arena.allocStruct<NvHybridRawThemeSnapshot>(ffi.sizeOf<NvHybridRawThemeSnapshot>());
        expect(themeFn(ops.hostCtx, surface, outTheme), ModStatus.ok.code);
        final decoded = RawThemeSnapshot.fromAbi(outTheme.ref);
        expect(decoded.colorScheme, RawColorScheme.dark);
        expect(decoded.fontScaleX1000, 1250);
        expect(decoded.scaleFactorX100, 200);

        final sinkCollector = DirectBytesSink();
        try {
          expect(localeFn(ops.hostCtx, surface, sinkCollector.nativeFunction, sinkCollector.context), ModStatus.ok.code);
          final reader = WireReader(sinkCollector.bytes);
          final loc = LocaleSnapshot.decodeWire(reader);
          reader.requireEnd();
          expect(loc.tag, 'ar-EG');
          expect(loc.uses24hClock, isTrue);
        } finally {
          sinkCollector.close();
        }
      });

      host.detachEventSink();
      expect(host.notifyThemeChanged(), ModStatus.ok.code);
      expect(events.length, 2);
    } finally {
      reg.close();
      sinkCallable.close();
    }
  });
}
