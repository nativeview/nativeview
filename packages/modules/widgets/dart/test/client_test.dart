import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_widgets_dart/nativeview_widgets_dart.dart';
import 'package:test/test.dart';

final class _MemoryWidgetsLocal implements WidgetsHostLocalProvider {
  final List<String?> reloads = [];
  final Map<String, ActiveLiveActivityInfo> activities = {};
  int _nextId = 1;

  @override
  void reloadTimelines(String? kind) => reloads.add(kind);

  @override
  List<ActiveWidgetInfo> activeWidgets() => const [
        ActiveWidgetInfo(kind: 'todos', family: 1, instanceId: 'todos:0', configId: 'work'),
      ];

  @override
  String sharedContainerDir() => '/tmp/nv-widgets-shared';

  @override
  String startLiveActivity(LiveActivityStartRequest req) {
    final id = 'act-${_nextId++}';
    activities[id] = ActiveLiveActivityInfo(
      activityId: id,
      kind: req.kind,
      rev: req.rev,
      isPromoted: true,
    );
    return id;
  }

  @override
  void updateLiveActivity(LiveActivityUpdateRequest req) {
    final cur = activities[req.activityId];
    if (cur == null) throw DirectException(ModStatus.invalidArg.code, 'unknown');
    activities[req.activityId] = ActiveLiveActivityInfo(
      activityId: cur.activityId,
      kind: cur.kind,
      rev: req.rev,
      isPromoted: cur.isPromoted,
    );
  }

  @override
  void endLiveActivity(LiveActivityEndRequest req) {
    if (activities.remove(req.activityId) == null) {
      throw DirectException(ModStatus.invalidArg.code, 'unknown');
    }
  }

  @override
  LiveActivityCapabilities liveActivityCapabilities() => const LiveActivityCapabilities(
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
  List<ActiveLiveActivityInfo> activeLiveActivities() => activities.values.toList();
}

final class _WireWidgetsTransport implements NvServiceTransport {
  final _MemoryWidgetsLocal backend = _MemoryWidgetsLocal();
  final List<StreamController<NvRawHostEvent>> _subs = [];
  int cancelCount = 0;

  int get activeSubscribers => _subs.length;

  void emitRaw(int eventId, Uint8List payload) {
    final ev = NvRawHostEvent(
      serviceId: WidgetsHostDirectConstants.serviceId,
      eventId: eventId,
      flags: 0,
      payload: payload,
    );
    for (final c in List<StreamController<NvRawHostEvent>>.from(_subs)) {
      if (!c.isClosed) c.add(ev);
    }
  }

  Future<void> closeAll() async {
    for (final c in List<StreamController<NvRawHostEvent>>.from(_subs)) {
      await c.close();
    }
    _subs.clear();
  }

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    final w = WireWriter();
    if (methodId == WidgetsHostDirectConstants.methodReloadTimelines) {
      backend.reloadTimelines(nvDecodeOptRawStr(request));
      return Uint8List(0);
    }
    if (methodId == WidgetsHostDirectConstants.methodSharedContainerDir) {
      return encodeUtf8Strict(backend.sharedContainerDir());
    }
    if (methodId == WidgetsHostDirectConstants.methodLiveActivityCapabilities) {
      backend.liveActivityCapabilities().encodeWire(w);
      return w.toBytes();
    }
    throw DirectException(ModStatus.unsupported.code, 'unsupported');
  }

  @override
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    NvCancelToken? cancelToken,
  }) async {
    throw DirectException(ModStatus.unsupported.code, 'no async');
  }

  @override
  Stream<NvRawHostEvent> events(int serviceId) {
    late final StreamController<NvRawHostEvent> ctrl;
    ctrl = StreamController<NvRawHostEvent>(
      onCancel: () {
        cancelCount += 1;
        _subs.remove(ctrl);
      },
    );
    _subs.add(ctrl);
    return ctrl.stream;
  }
}

void main() {
  tearDown(NvServiceRegistry.clear);

  test('WidgetsHostClient in-process and default registry', () {
    NvServiceRegistry.clear();
    final provider = _MemoryWidgetsLocal();
    NvServiceRegistry.registerProvider(WidgetsHostDirectConstants.serviceId, provider);

    final client = WidgetsHostClient();
    client.reloadTimelines('todos');
    client.reloadTimelines(null);
    expect(provider.reloads, ['todos', null]);
    expect(client.activeWidgets().single.kind, 'todos');
    expect(client.sharedContainerDir(), '/tmp/nv-widgets-shared');
    expect(client.liveActivityCapabilities().supported, isTrue);

    final aid = client.startLiveActivity(
      LiveActivityStartRequest(
        kind: 'celestial',
        instanceId: 'main',
        rev: 1,
        stateBytes: Uint8List.fromList([1, 2, 3]),
        relevanceScore: 90,
      ),
    );
    expect(aid, 'act-1');
    client.updateLiveActivity(
      LiveActivityUpdateRequest(
        activityId: aid,
        rev: 2,
        stateBytes: Uint8List.fromList([4, 5]),
        relevanceScore: 95,
      ),
    );
    expect(client.activeLiveActivities().single.rev, 2);
    client.endLiveActivity(
      LiveActivityEndRequest(
        activityId: aid,
        finalRev: 3,
        finalStateBytes: Uint8List.fromList([6]),
        dismissalPolicy: LiveActivityDismissalPolicy.immediate,
      ),
    );
    expect(client.activeLiveActivities(), isEmpty);
  });

  test('WidgetsHostClient wire transport events: fan-out, pause/resume, cancel, malformed', () async {
    final tx = _WireWidgetsTransport();
    final client = WidgetsHostClient.transport(tx);

    client.reloadTimelines('focus');
    expect(client.sharedContainerDir(), '/tmp/nv-widgets-shared');
    expect(client.liveActivityCapabilities().supported, isTrue);

    var changedA = 0;
    var changedB = 0;
    final tokens = <String>[];
    final pts = <String>[];
    final actions = <String>[];

    final subA = client.widgetsChanged.listen((_) => changedA += 1);
    final subB = client.widgetsChanged.listen((_) => changedB += 1);
    final subTok = client.liveActivityPushToken.listen((e) => tokens.add(e.tokenHex));
    final subPts = client.liveActivityPushToStartToken.listen((e) => pts.add(e.tokenHex));
    final subAct = client.liveActivityAction.listen((e) => actions.add(e.actionId));

    expect(tx.activeSubscribers, 5);
    subB.pause();

    tx.emitRaw(WidgetsHostDirectConstants.eventWidgetsChanged, Uint8List.fromList([0x01]));
    tx.emitRaw(WidgetsHostDirectConstants.eventLiveActivityAction, Uint8List.fromList([0xFF]));

    tx.emitRaw(WidgetsHostDirectConstants.eventWidgetsChanged, Uint8List(0));
    tx.emitRaw(
      WidgetsHostDirectConstants.eventLiveActivityPushToken,
      const WidgetsHostLiveActivityPushTokenEvent(activityId: 'act-1', tokenHex: 'deadbeef').encodeWire(),
    );
    tx.emitRaw(
      WidgetsHostDirectConstants.eventLiveActivityPushToStartToken,
      const WidgetsHostLiveActivityPushToStartTokenEvent(tokenHex: 'cafebabe').encodeWire(),
    );
    tx.emitRaw(
      WidgetsHostDirectConstants.eventLiveActivityAction,
      const WidgetsHostLiveActivityActionEvent(
        activityId: 'act-1',
        actionId: 'toggle',
        url: 'nv://toggle',
      ).encodeWire(),
    );
    await Future<void>.delayed(Duration.zero);

    expect(changedA, 1);
    expect(changedB, 0);
    expect(tokens, ['deadbeef']);
    expect(pts, ['cafebabe']);
    expect(actions, ['toggle']);

    await subA.cancel();
    subB.resume();
    await Future<void>.delayed(Duration.zero);
    expect(changedB, 1);

    await subB.cancel();
    await subTok.cancel();
    await subPts.cancel();
    await subAct.cancel();
    expect(tx.activeSubscribers, 0);
    expect(tx.cancelCount, 5);
    await tx.closeAll();
  });

  test('WidgetsHostClient delivers events across live libnv_runtime router transport', () async {
    final libPath = Platform.environment['NV_RUNTIME_LIB'];
    if (libPath == null || libPath.isEmpty || !File(libPath).existsSync()) {
      markTestSkipped('NV_RUNTIME_LIB unset');
      return;
    }
    final api = RuntimeApi.open(libPath);
    final session = RuntimeSession(api);
    final transport = session.routerTransport();
    final client = WidgetsHostClient.transport(transport);
    try {
      var changed = 0;
      final sub = client.widgetsChanged.listen((_) => changed += 1);
      session.pushHostEvent(
        WidgetsHostDirectConstants.serviceId,
        WidgetsHostDirectConstants.eventWidgetsChanged,
        Uint8List(0),
      );
      await Future<void>.delayed(Duration.zero);
      expect(changed, 1);
      await sub.cancel();

      var hits = 0;
      for (var i = 0; i < 40; i++) {
        final s = client.liveActivityPushToStartToken.listen((_) => hits += 1);
        session.pushHostEvent(
          WidgetsHostDirectConstants.serviceId,
          WidgetsHostDirectConstants.eventLiveActivityPushToStartToken,
          const WidgetsHostLiveActivityPushToStartTokenEvent(tokenHex: 'cafebabe').encodeWire(),
        );
        await Future<void>.delayed(Duration.zero);
        await s.cancel();
      }
      expect(hits, greaterThanOrEqualTo(40));
    } finally {
      transport.dispose();
      session.dispose();
    }
  });
}
