import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_widgets_dart/web.dart';
import 'package:test/test.dart';

void main() {
  test('generated widget tables expose nv.widget.style and nv.widget.action metadata', () {
    expect(NvWidgetsTables.all.map((t) => t.name).toList(), <String>[
      'nv.widget.style',
      'nv.widget.action',
    ]);
    expect(WidgetStyleTable.words, 4);
    expect(WidgetStyleTable.dense, isFalse);
    expect(WidgetActionTable.words, 8);
    expect(WidgetActionTable.dense, isFalse);
    expect(NvImageAccentMode.accentedDesaturated, 4);
    expect(NvWidgetActionCodec.rpcCbor, 1);
  });

  test('web-safe hybrid widget types round-trip wire and binary codecs', () {
    const widget = ActiveWidgetInfo(
      kind: 'todos',
      family: 2,
      instanceId: 'inst-42',
      configId: 'cfg-work',
    );
    final wire = WireWriter();
    widget.encodeWire(wire);
    final decodedWire = ActiveWidgetInfo.decodeWire(WireReader(wire.toBytes()));
    expect(decodedWire.kind, 'todos');
    expect(decodedWire.family, 2);
    expect(decodedWire.instanceId, 'inst-42');
    expect(decodedWire.configId, 'cfg-work');

    final bin = BinWriter();
    widget.encodeBin(bin);
    final decodedBin = ActiveWidgetInfo.decodeBin(BinReader(bin.toBytes()));
    expect(decodedBin.kind, 'todos');
    expect(decodedBin.instanceId, 'inst-42');
    expect(decodedBin.configId, 'cfg-work');

    final startReq = LiveActivityStartRequest(
      kind: 'delivery',
      instanceId: 'order-7',
      rev: 3,
      stateBytes: Uint8List.fromList(<int>[1, 2, 3, 4]),
      staleDateEpochS: 1700000000,
      relevanceScore: 0.75,
      summary: const LiveActivitySummary(
        title: 'Arriving soon',
        subtitle: '2 stops away',
        shortCriticalText: '5m',
        progress: 0.65,
        accentRgba: 0x2563EBFF,
        segments: <LiveActivitySegment>[
          LiveActivitySegment(length: 65, colorRgba: 0x2563EBFF),
          LiveActivitySegment(length: 35, colorRgba: 0xE2E8F0FF),
        ],
        points: <LiveActivityPoint>[
          LiveActivityPoint(position: 0.5, colorRgba: 0x10B981FF),
        ],
        styledByProgress: true,
        trackerIconUri: 'res://drawable/ic_car',
        startIconUri: null,
        endIconUri: null,
        timer: LiveActivityTimer(targetUnixMs: 1700003600000, countDown: true),
        url: 'myapp://delivery/7',
        actions: <LiveActivityAction>[
          LiveActivityAction(id: 'call', label: 'Call', url: null, foreground: false),
        ],
      ),
    );
    final startWire = WireWriter();
    startReq.encodeWire(startWire);
    final decodedStart = LiveActivityStartRequest.decodeWire(WireReader(startWire.toBytes()));
    expect(decodedStart.kind, 'delivery');
    expect(decodedStart.rev, 3);
    expect(decodedStart.stateBytes, <int>[1, 2, 3, 4]);
    expect(decodedStart.staleDateEpochS, 1700000000);
    expect(decodedStart.relevanceScore, closeTo(0.75, 1e-6));
    expect(decodedStart.summary, isNotNull);
    expect(decodedStart.summary!.title, 'Arriving soon');
    expect(decodedStart.summary!.subtitle, '2 stops away');
    expect(decodedStart.summary!.shortCriticalText, '5m');
    expect(decodedStart.summary!.progress, closeTo(0.65, 1e-5));
    expect(decodedStart.summary!.accentRgba, 0x2563EBFF);
    expect(decodedStart.summary!.segments.length, 2);
    expect(decodedStart.summary!.segments[0].length, 65);
    expect(decodedStart.summary!.segments[1].colorRgba, 0xE2E8F0FF);

    final endReq = LiveActivityEndRequest(
      activityId: 'act-1',
      finalRev: 4,
      finalStateBytes: Uint8List.fromList(<int>[9, 8]),
      dismissalPolicy: LiveActivityDismissalPolicy.afterDate,
      dismissAfterEpochS: 1700000300,
      summary: null,
    );
    final endWire = WireWriter();
    endReq.encodeWire(endWire);
    final decodedEnd = LiveActivityEndRequest.decodeWire(WireReader(endWire.toBytes()));
    expect(decodedEnd.activityId, 'act-1');
    expect(decodedEnd.dismissalPolicy, LiveActivityDismissalPolicy.afterDate);
    expect(decodedEnd.dismissAfterEpochS, 1700000300);
    expect(decodedEnd.summary, isNull);
  });
}
