import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_video_dart/nativeview_video_dart.dart';
import 'package:test/test.dart';

final class _MemoryVideoTransport implements NvServiceTransport {
  _MemoryVideoTransport(this.host);

  final NvVideoHost host;
  final _subs = <StreamController<NvRawHostEvent>>[];
  int cancelCount = 0;
  int get activeSubscribers => _subs.length;

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    if (serviceId != VideoDirectConstants.serviceId) {
      throw DirectException(ModStatus.unsupported.code, 'unknown service');
    }
    final surf = nvSurfaceToken(surfaceId: 1, reloadGen: 1);
    final r = WireReader(request);
    final w = WireWriter();
    switch (methodId) {
      case VideoDirectConstants.methodCapabilities:
        host.capabilities(surf).encodeWire(w);
      case VideoDirectConstants.methodCreateSession:
        w.putU32(host.createSession(surf, VideoPlayerConfig.decodeWire(r)));
      case VideoDirectConstants.methodCloseSession:
        host.closeSession(surf, r.readU32());
      case VideoDirectConstants.methodPlay:
        host.play(surf, r.readU32());
      case VideoDirectConstants.methodPause:
        host.pause(surf, r.readU32());
      case VideoDirectConstants.methodSeekMs:
        host.seekMs(surf, r.readU32(), r.readU64());
      case VideoDirectConstants.methodSetVolume:
        host.setVolume(surf, r.readU32(), r.readF32());
      case VideoDirectConstants.methodSetMuted:
        host.setMuted(surf, r.readU32(), r.readBool());
      case VideoDirectConstants.methodSetLooping:
        host.setLooping(surf, r.readU32(), r.readBool());
      case VideoDirectConstants.methodSetPlaybackRate:
        host.setPlaybackRate(surf, r.readU32(), r.readF32());
      case VideoDirectConstants.methodPlaybackState:
        host.playbackState(surf, r.readU32()).encodeWire(w);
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
        if (serviceId == VideoDirectConstants.serviceId) _subs.add(ctrl);
      },
      onCancel: () {
        if (_subs.remove(ctrl)) cancelCount += 1;
      },
    );
    return ctrl.stream;
  }

  void emitRaw(int eventId, Uint8List payload) {
    final ev = NvRawHostEvent(
      serviceId: VideoDirectConstants.serviceId,
      eventId: eventId,
      flags: 0,
      payload: payload,
    );
    for (final c in List<StreamController<NvRawHostEvent>>.of(_subs)) {
      if (!c.isClosed) c.add(ev);
    }
  }

  void emitProgress(int sid, int posMs, int durMs, int bufMs) {
    emitRaw(
      VideoDirectConstants.eventProgress,
      VideoProgressEvent(sessionId: sid, positionMs: posMs, durationMs: durMs, bufferedMs: bufMs).encodeWire(),
    );
  }

  void emitState(int sid, VideoPlaybackState state) {
    emitRaw(
      VideoDirectConstants.eventStateChanged,
      VideoStateChangedEvent(sessionId: sid, state: state).encodeWire(),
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
  test('NvVideoHost in-process and default registry client', () {
    final backend = InMemoryVideoBackend();
    final host = NvVideoHost(backend: backend);
    host.registerDefault();
    try {
      final client = VideoClient();
      expect(client.capabilities().supported, isTrue);

      final sid = client.createSession(
        const VideoPlayerConfig(
          sourceUri: 'https://example.com/clip.mp4',
          autoplay: false,
          muted: false,
          looping: false,
          allowBackgroundAudio: false,
          volume: 0.75,
          playbackRate: 1.0,
          progressIntervalMs: 250,
        ),
      );
      backend.simulatePrepared(sid, durationMs: 60000, width: 1280, height: 720);
      client.play(sid);
      client.seekMs(sid, 12000);
      client.setMuted(sid, true);
      client.setPlaybackRate(sid, 1.5);
      final snap = client.playbackState(sid);
      expect(snap.state, VideoPlaybackState.playing);
      expect(snap.positionMs, 12000);
      expect(snap.muted, isTrue);

      expect(() => client.setPlaybackRate(sid, 0.0), throwsA(isA<DirectException>()));
      client.closeSession(sid);
    } finally {
      NvServiceRegistry.unregisterProvider(VideoDirectConstants.serviceId);
      host.dispose();
    }
  });

  test('VideoClient wire transport events: fan-out, pause/resume, cancel, malformed', () async {
    final backend = InMemoryVideoBackend();
    final host = NvVideoHost(backend: backend);
    final tx = _MemoryVideoTransport(host);
    final client = VideoClient.transport(tx);
    try {
      final sid = client.createSession(
        const VideoPlayerConfig(
          sourceUri: 'https://example.com/clip.mp4',
          autoplay: false,
          muted: false,
          looping: false,
          allowBackgroundAudio: false,
          volume: 1.0,
          playbackRate: 1.0,
          progressIntervalMs: 250,
        ),
      );
      final seenA = <int>[];
      final seenB = <int>[];
      final states = <VideoPlaybackState>[];

      final subA = client.progress.listen((e) => seenA.add(e.positionMs));
      final subB = client.progress.listen((e) => seenB.add(e.positionMs));
      final subSt = client.stateChanged.listen((e) => states.add(e.state));

      subB.pause();
      tx.emitRaw(VideoDirectConstants.eventProgress, Uint8List.fromList(<int>[0xFF]));
      tx.emitProgress(sid, 1000, 60000, 10000);
      tx.emitProgress(sid, 2000, 60000, 15000);
      tx.emitState(sid, VideoPlaybackState.playing);
      await Future<void>.delayed(Duration.zero);

      expect(seenA, <int>[1000, 2000]);
      expect(seenB, isEmpty);
      expect(states, <VideoPlaybackState>[VideoPlaybackState.playing]);

      await subA.cancel();
      subB.resume();
      await Future<void>.delayed(Duration.zero);
      expect(seenB, <int>[1000, 2000]);

      tx.emitProgress(sid, 3000, 60000, 20000);
      await Future<void>.delayed(Duration.zero);
      expect(seenA, <int>[1000, 2000]);
      expect(seenB, <int>[1000, 2000, 3000]);

      await subB.cancel();
      await subSt.cancel();
      expect(tx.activeSubscribers, 0);
      expect(tx.cancelCount, 3);
      client.closeSession(sid);
      await tx.closeAll();
    } finally {
      host.dispose();
    }
  });

  test('VideoClient delivers events across live libnv_runtime router transport', () async {
    final libPath = Platform.environment['NV_RUNTIME_LIB'];
    if (libPath == null || libPath.isEmpty || !File(libPath).existsSync()) {
      markTestSkipped('NV_RUNTIME_LIB unset');
      return;
    }

    final api = RuntimeApi.open(libPath);
    final session = RuntimeSession(api);
    final transport = session.routerTransport();
    final client = VideoClient.transport(transport);
    try {
      final seen1 = <int>[];
      final seen2 = <int>[];
      final s1 = client.progress.listen((e) => seen1.add(e.positionMs));
      final s2 = client.progress.listen((e) => seen2.add(e.positionMs));

      session.pushHostEvent(
        VideoDirectConstants.serviceId,
        VideoDirectConstants.eventProgress,
        const VideoProgressEvent(sessionId: 1, positionMs: 5000, durationMs: 60000, bufferedMs: 12000).encodeWire(),
      );
      await Future<void>.delayed(Duration.zero);
      expect(seen1, <int>[5000]);
      expect(seen2, <int>[5000]);
      await s1.cancel();
      await s2.cancel();

      var hits = 0;
      for (var i = 0; i < 50; i++) {
        final s = client.stateChanged.listen((_) => hits += 1);
        session.pushHostEvent(
          VideoDirectConstants.serviceId,
          VideoDirectConstants.eventStateChanged,
          const VideoStateChangedEvent(sessionId: 1, state: VideoPlaybackState.playing).encodeWire(),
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
