import 'dart:ffi' as ffi;
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_widgets_dart/nativeview_widgets_dart.dart';
import 'package:test/test.dart';

typedef _ReloadTimelinesDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  int,
  ffi.Pointer<ffi.Uint8>,
  int,
);
typedef _ActiveWidgetsDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  ffi.Pointer<ffi.NativeFunction<NvBytesSinkNative>>,
  ffi.Pointer<ffi.Void>,
);
typedef _StartLiveActivityDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  ffi.Pointer<ffi.Uint8>,
  int,
  ffi.Pointer<ffi.NativeFunction<NvBytesSinkNative>>,
  ffi.Pointer<ffi.Void>,
);

final class _FakeWidgetsHost implements HybridWidgetsHostHost {
  final List<String?> reloadedKinds = <String?>[];
  final List<ActiveWidgetInfo> widgets = <ActiveWidgetInfo>[
    const ActiveWidgetInfo(
      kind: 'focus',
      family: 1,
      instanceId: 'w-1',
      configId: null,
    ),
  ];

  @override
  void reloadTimelines(NvSurfaceToken surface, String? kind) {
    reloadedKinds.add(kind);
  }

  @override
  List<ActiveWidgetInfo> activeWidgets(NvSurfaceToken surface) => widgets;

  @override
  String sharedContainerDir(NvSurfaceToken surface) => '/tmp/nv-widgets-group';

  @override
  String startLiveActivity(NvSurfaceToken surface, LiveActivityStartRequest req) =>
      'act:${req.kind}:${req.instanceId}:${req.rev}';

  @override
  void updateLiveActivity(NvSurfaceToken surface, LiveActivityUpdateRequest req) {}

  @override
  void endLiveActivity(NvSurfaceToken surface, LiveActivityEndRequest req) {}

  @override
  LiveActivityCapabilities liveActivityCapabilities(NvSurfaceToken surface) =>
      const LiveActivityCapabilities(
        supported: true,
        enabled: true,
        promotedEnabled: true,
        supportsProgressStyle: true,
        supportsRemotePush: true,
        reserved0: 0,
        reserved1: 0,
        reserved2: 0,
      );

  @override
  List<ActiveLiveActivityInfo> activeLiveActivities(NvSurfaceToken surface) =>
      const <ActiveLiveActivityInfo>[];
}

void main() {
  test('WidgetsHostHostRegistration binds vtable, invokes thunks, and unregisters cleanly', () {
    final host = _FakeWidgetsHost();
    final reg = WidgetsHostHostRegistration(host);
    addTearDown(reg.close);

    final ops = reg.opsPointer;
    expect(ops.ref.header.interfaceId, WidgetsHostHostRegistration.serviceId);
    expect(ops.ref.header.abiVersion, nvDirectAbiVersion);

    var registeredCount = 0;
    var unregisteredCount = 0;
    final rc = reg.registerWith(
      (serviceId, schemaHash, ptr, size) {
        registeredCount += 1;
        expect(serviceId, WidgetsHostHostRegistration.serviceId);
        expect(ptr, ops.cast<ffi.Void>());
        expect(size, ffi.sizeOf<NvModWidgetsHostHostOps>());
        return ModStatus.ok.code;
      },
      unregFn: (serviceId, schemaHash, ptr) {
        unregisteredCount += 1;
        return ModStatus.ok.code;
      },
    );
    expect(rc, ModStatus.ok.code);
    expect(reg.isRegistered, isTrue);
    expect(registeredCount, 1);

    final surface = nvSurfaceToken(surfaceId: 2, reloadGen: 1);

    // Invoke reloadTimelines(None) and reloadTimelines(Some("todos")) through raw C vtable.
    final reloadFn = ops.ref.reloadTimelines.asFunction<_ReloadTimelinesDart>();
    expect(reloadFn(ops.ref.hostCtx, surface, 0, ffi.nullptr, 0), ModStatus.ok.code);
    HybridArena.using<void>((arena) {
      final slice = arena.bufferSlice(Uint8List.fromList('todos'.codeUnits));
      expect(reloadFn(ops.ref.hostCtx, surface, 1, slice.ptr, slice.len), ModStatus.ok.code);
    });
    expect(host.reloadedKinds, <String?>[null, 'todos']);

    // Invoke activeWidgets via NvBytesSink callback and decode returned wire bytes.
    Uint8List? captured;
    final sink = ffi.NativeCallable<NvBytesSinkNative>.isolateLocal(
      (ffi.Pointer<ffi.Void> ctx, ffi.Pointer<ffi.Uint8> ptr, int len) {
        captured = Uint8List.fromList(ptr.asTypedList(len));
      },
    );
    addTearDown(sink.close);
    final activeFn = ops.ref.activeWidgets.asFunction<_ActiveWidgetsDart>();
    expect(activeFn(ops.ref.hostCtx, surface, sink.nativeFunction, ffi.nullptr), ModStatus.ok.code);
    expect(captured, isNotNull);
    final reader = WireReader(captured!);
    expect(reader.readU32(), 1);
    final decoded = ActiveWidgetInfo.decodeWire(reader);
    expect(decoded.kind, 'focus');
    expect(decoded.instanceId, 'w-1');

    // Invoke startLiveActivity via raw C vtable.
    Uint8List? startOut;
    final startSink = ffi.NativeCallable<NvBytesSinkNative>.isolateLocal(
      (ffi.Pointer<ffi.Void> ctx, ffi.Pointer<ffi.Uint8> ptr, int len) {
        startOut = Uint8List.fromList(ptr.asTypedList(len));
      },
    );
    addTearDown(startSink.close);
    final startFn = ops.ref.startLiveActivity.asFunction<_StartLiveActivityDart>();
    final req = LiveActivityStartRequest(
      kind: 'timer',
      instanceId: 't-9',
      rev: 1,
      stateBytes: Uint8List.fromList(<int>[7]),
      staleDateEpochS: null,
      relevanceScore: 0.5,
      summary: null,
    );
    final w = WireWriter();
    req.encodeWire(w);
    HybridArena.using<void>((arena) {
      final buf = arena.bufferSlice(w.toBytes());
      expect(
        startFn(ops.ref.hostCtx, surface, buf.ptr, buf.len, startSink.nativeFunction, ffi.nullptr),
        ModStatus.ok.code,
      );
    });
    expect(startOut, isNotNull);
    expect(String.fromCharCodes(startOut!), 'act:timer:t-9:1');

    reg.close();
    expect(reg.isClosed, isTrue);
    expect(reg.isRegistered, isFalse);
    expect(unregisteredCount, 1);
  });
}
