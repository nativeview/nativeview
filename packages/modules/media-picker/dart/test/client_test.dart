import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_media_picker_dart/api.dart';
import 'package:test/test.dart';

PickedMedia _item(String id, {MediaKind kind = MediaKind.image}) => PickedMedia(
      assetId: id,
      uriOrPath: 'file:///tmp/$id.jpg',
      mimeType: kind == MediaKind.video ? 'video/mp4' : 'image/jpeg',
      kind: kind,
      width: 1280,
      height: 720,
      durationMs: 0,
      fileSizeBytes: 4096,
      thumbnailUri: null,
    );

final class _MemoryMediaPickerTransport implements NvServiceTransport {
  final _subs = <StreamController<NvRawHostEvent>>[];
  int _nextId = 10;
  int cancelCount = 0;

  int get activeSubscribers => _subs.length;

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    if (serviceId != MediaPickerDirectConstants.serviceId) {
      throw DirectException(ModStatus.unsupported.code, 'unknown service');
    }
    final w = WireWriter();
    switch (methodId) {
      case MediaPickerDirectConstants.methodCapabilities:
        const MediaPickerCapabilities(
          supportsPhotoPicker: true,
          supportsEmbeddedPicker: true,
          supportsSystemCamera: true,
          supportsVideo: true,
          supportsMultiSelect: true,
          supportsOrderedSelection: true,
          reserved0: 0,
          reserved1: 0,
        ).encodeWire(w);
      case MediaPickerDirectConstants.methodOpenEmbedded:
        w.putU32(_nextId++);
      case MediaPickerDirectConstants.methodUpdateEmbedded:
      case MediaPickerDirectConstants.methodDeselectItems:
      case MediaPickerDirectConstants.methodCloseEmbedded:
        final r = WireReader(request);
        if (r.readU32() == 0) throw DirectException(ModStatus.notFound.code, 'not found');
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
  }) async {
    if (cancelToken?.isCancelled ?? false) {
      throw DirectException(ModStatus.cancelled.code, 'cancelled');
    }
    final w = WireWriter();
    if (methodId == MediaPickerDirectConstants.methodPickMedia) {
      w.putU32(1);
      _item('dart-wire-1').encodeWire(w);
    } else if (methodId == MediaPickerDirectConstants.methodCaptureMedia) {
      w.putBool(true);
      _item('dart-cap-1', kind: MediaKind.video).encodeWire(w);
    } else {
      throw DirectException(ModStatus.unsupported.code, 'unknown async method');
    }
    return w.toBytes();
  }

  @override
  Stream<NvRawHostEvent> events(int serviceId) {
    late final StreamController<NvRawHostEvent> ctrl;
    ctrl = StreamController<NvRawHostEvent>(
      onListen: () {
        if (serviceId == MediaPickerDirectConstants.serviceId) _subs.add(ctrl);
      },
      onCancel: () {
        if (_subs.remove(ctrl)) cancelCount += 1;
      },
    );
    return ctrl.stream;
  }

  void emitRaw(int eventId, Uint8List payload) {
    final ev = NvRawHostEvent(
      serviceId: MediaPickerDirectConstants.serviceId,
      eventId: eventId,
      flags: 0,
      payload: payload,
    );
    for (final c in List<StreamController<NvRawHostEvent>>.of(_subs)) {
      if (!c.isClosed) c.add(ev);
    }
  }

  void emitSelection(int pickerId, List<PickedMedia> items) {
    emitRaw(
      MediaPickerDirectConstants.eventSelectionChanged,
      MediaPickerSelectionChangedEvent(pickerId: pickerId, items: items).encodeWire(),
    );
  }

  void emitClosed(int pickerId, EmbeddedCloseReason reason) {
    emitRaw(
      MediaPickerDirectConstants.eventEmbeddedClosed,
      MediaPickerEmbeddedClosedEvent(pickerId: pickerId, reason: reason).encodeWire(),
    );
  }

  Future<void> closeAll() async {
    for (final c in List<StreamController<NvRawHostEvent>>.of(_subs)) {
      await c.close();
    }
    _subs.clear();
  }
}

void main() {
  test('DartMediaPickerHost in-process and default registry client', () async {
    final host = DartMediaPickerHost(
      advertisedCapabilities: const MediaPickerCapabilities(
        supportsPhotoPicker: true,
        supportsEmbeddedPicker: true,
        supportsSystemCamera: true,
        supportsVideo: true,
        supportsMultiSelect: true,
        supportsOrderedSelection: true,
        reserved0: 0,
        reserved1: 0,
      ),
      onPickMedia: (_) async => <PickedMedia>[_item('inproc-1')],
      onCaptureMedia: (_) async => _item('inproc-cap'),
    );
    host.registerDefault();
    try {
      final client = MediaPickerClient();
      expect(client.capabilities().supportsPhotoPicker, isTrue);

      final picked = await client.pickMedia(
        const MediaPickerOptions(
          filter: MediaFilter.images,
          maxSelection: 3,
          orderedSelection: true,
          includeThumbnails: false,
          preselectedAssetIds: <String>[],
        ),
      );
      expect(picked.map((e) => e.assetId), <String>['inproc-1']);

      final cap = await client.captureMedia(
        const SystemCaptureOptions(
          mode: MediaCaptureMode.photo,
          facing: MediaCameraFacing.back,
          maxVideoDurationSecs: 0,
        ),
      );
      expect(cap?.assetId, 'inproc-cap');

      final pid = client.openEmbedded(
        const EmbeddedPickerOptions(
          filter: MediaFilter.images,
          maxSelection: 4,
          orderedSelection: true,
          continuousSelection: true,
          showSearchBar: false,
          showAlbums: true,
          accentColorRgba: 0,
          preselectedAssetIds: <String>[],
        ),
      );
      client.deselectItems(pid, const <String>['inproc-1']);
      client.closeEmbedded(pid);
      expect(() => client.closeEmbedded(pid), throwsA(isA<DirectException>()));
    } finally {
      NvServiceRegistry.unregisterProvider(MediaPickerDirectConstants.serviceId);
    }
  });

  test('MediaPickerClient wire transport events: fan-out, pause/resume, cancel, malformed', () async {
    final tx = _MemoryMediaPickerTransport();
    final client = MediaPickerClient.transport(tx);

    final picked = await client.pickMedia(
      const MediaPickerOptions(
        filter: MediaFilter.images,
        maxSelection: 2,
        orderedSelection: false,
        includeThumbnails: false,
        preselectedAssetIds: <String>[],
      ),
    );
    expect(picked.first.assetId, 'dart-wire-1');

    final seenA = <int>[];
    final seenB = <int>[];
    final closed = <EmbeddedCloseReason>[];

    final subA = client.selectionChanged.listen((e) => seenA.add(e.pickerId));
    final subB = client.selectionChanged.listen((e) => seenB.add(e.pickerId));
    final subClose = client.embeddedClosed.listen((e) => closed.add(e.reason));

    expect(tx.activeSubscribers, 3);
    subB.pause();
    tx.emitRaw(MediaPickerDirectConstants.eventSelectionChanged, Uint8List.fromList(<int>[0xFF, 0x00]));
    tx.emitSelection(1, <PickedMedia>[_item('a')]);
    tx.emitSelection(2, <PickedMedia>[_item('b')]);
    tx.emitClosed(1, EmbeddedCloseReason.userDismissed);
    await Future<void>.delayed(Duration.zero);

    expect(seenA, <int>[1, 2]);
    expect(seenB, isEmpty);
    expect(closed, <EmbeddedCloseReason>[EmbeddedCloseReason.userDismissed]);

    await subA.cancel();
    subB.resume();
    await Future<void>.delayed(Duration.zero);
    expect(seenB, <int>[1, 2]);

    tx.emitSelection(3, const <PickedMedia>[]);
    await Future<void>.delayed(Duration.zero);
    expect(seenA, <int>[1, 2]);
    expect(seenB, <int>[1, 2, 3]);

    await subB.cancel();
    await subClose.cancel();
    expect(tx.activeSubscribers, 0);
    expect(tx.cancelCount, 3);
    await tx.closeAll();
  });

  test('MediaPickerClient delivers events across live libnv_runtime router transport', () async {
    final libPath = Platform.environment['NV_RUNTIME_LIB'];
    if (libPath == null || libPath.isEmpty || !File(libPath).existsSync()) {
      markTestSkipped('NV_RUNTIME_LIB unset');
      return;
    }

    final api = RuntimeApi.open(libPath);
    final session = RuntimeSession(api);
    final transport = session.routerTransport();
    final client = MediaPickerClient.transport(transport);

    try {
      final seen1 = <int>[];
      final seen2 = <int>[];
      final s1 = client.selectionChanged.listen((e) => seen1.add(e.pickerId));
      final s2 = client.selectionChanged.listen((e) => seen2.add(e.pickerId));

      session.pushHostEvent(
        MediaPickerDirectConstants.serviceId,
        MediaPickerDirectConstants.eventSelectionChanged,
        MediaPickerSelectionChangedEvent(pickerId: 7, items: <PickedMedia>[_item('rt')]).encodeWire(),
      );
      await Future<void>.delayed(Duration.zero);
      expect(seen1, <int>[7]);
      expect(seen2, <int>[7]);

      await s1.cancel();
      await s2.cancel();

      // Stress loop
      var hits = 0;
      for (var i = 0; i < 50; i++) {
        final s = client.embeddedClosed.listen((_) => hits += 1);
        session.pushHostEvent(
          MediaPickerDirectConstants.serviceId,
          MediaPickerDirectConstants.eventEmbeddedClosed,
          const MediaPickerEmbeddedClosedEvent(pickerId: 7, reason: EmbeddedCloseReason.programmatic).encodeWire(),
        );
        await Future<void>.delayed(Duration.zero);
        await s.cancel();
      }
      expect(hits, greaterThanOrEqualTo(50));
    } finally {
      transport.dispose();
      session.dispose();
    }
  });
}
