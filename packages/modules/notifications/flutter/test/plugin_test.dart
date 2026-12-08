import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_host/ffi.dart' show nvSurfaceToken;
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_notifications_flutter/ffi.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  const methodChannel = MethodChannel(nvNotificationsFlutterChannelName);

  tearDown(() {
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(methodChannel, null);
  });

  test('all 6 MethodChannel operations round-trip through FlutterNotificationsAdapter and host', () async {
    final calls = <MethodCall>[];
    var permission = NotificationPermission.notDetermined.rawValue;
    final active = <String, Map<Object?, Object?>>{};
    final pendingEvents = <Map<String, Object?>>[];

    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(methodChannel, (call) async {
      calls.add(call);
      switch (call.method) {
        case 'checkPermission':
          return permission;
        case 'requestPermission':
          permission = NotificationPermission.granted.rawValue;
          return permission;
        case 'scheduleOrShow':
          final args = call.arguments as Map<Object?, Object?>;
          active[args['id']! as String] = args;
          return null;
        case 'cancelNotification':
          final args = call.arguments as Map<Object?, Object?>;
          active.remove(args['id']! as String);
          return null;
        case 'cancelAll':
          active.clear();
          return null;
        case 'pollEvents':
          final out = List<Map<String, Object?>>.from(pendingEvents);
          pendingEvents.clear();
          return out;
        default:
          throw MissingPluginException('unknown ${call.method}');
      }
    });

    final adapter = FlutterNotificationsAdapter(platformOverride: TargetPlatform.macOS);
    final host = DartNotificationsHost(adapter: adapter);
    final client = NotificationsClient(host);

    // 1. checkPermission (async & primed sync).
    expect(await adapter.checkPermissionAsync(), NotificationPermission.notDetermined);
    expect(client.checkPermission(), NotificationPermission.notDetermined);
    await adapter.flushPending();

    // 2. requestPermission (async updates cache for checkPermissionSync).
    expect(await client.requestPermission(requestId: 1), NotificationPermission.granted);
    expect(client.checkPermission(), NotificationPermission.granted);
    await adapter.flushPending();

    // 3. scheduleOrShow (async & sync via host).
    const req = NotificationRequest(
      id: 'deploy-1',
      title: 'Deploy Ready',
      body: 'All targets succeeded',
      subtitle: 'Production',
      tag: 'deploys',
      urgency: NotificationUrgency.critical,
      silent: true,
      actionLabels: <String>['Open', 'Rollback'],
    );
    await adapter.scheduleOrShowAsync(req);
    expect(active['deploy-1']?['title'], 'Deploy Ready');
    expect(active['deploy-1']?['subtitle'], 'Production');
    expect(active['deploy-1']?['tag'], 'deploys');
    expect(active['deploy-1']?['urgency'], NotificationUrgency.critical.rawValue);
    expect(active['deploy-1']?['silent'], isTrue);
    expect(active['deploy-1']?['actionLabels'], <String>['Open', 'Rollback']);

    client.scheduleOrShow(const NotificationRequest(
      id: 'deploy-2',
      title: 'Second Alert',
      body: 'Body 2',
      subtitle: null,
      tag: null,
      urgency: NotificationUrgency.low,
      silent: false,
      actionLabels: <String>[],
    ));
    await adapter.flushPending();
    expect(active.keys, containsAll(<String>['deploy-1', 'deploy-2']));

    // 4. cancelNotification.
    await adapter.cancelNotificationAsync('deploy-1');
    expect(active.containsKey('deploy-1'), isFalse);
    expect(active.containsKey('deploy-2'), isTrue);

    // 5. cancelAll.
    client.cancelAll();
    await adapter.flushPending();
    expect(active, isEmpty);

    // 6. pollEvents (async direct + sync ring drain after refresh).
    pendingEvents.addAll(<Map<String, Object?>>[
      <String, Object?>{'kind': NotificationEventKind.clicked.rawValue, 'id': 'deploy-1', 'actionIndex': 1},
      <String, Object?>{'kind': NotificationEventKind.dismissed.rawValue, 'id': 'deploy-2', 'actionIndex': null},
    ]);
    final polled = await adapter.pollEventsAsync();
    expect(polled.length, 2);
    expect(polled[0].kind, NotificationEventKind.clicked);
    expect(polled[0].id, 'deploy-1');
    expect(polled[0].actionIndex, 1);
    expect(polled[1].kind, NotificationEventKind.dismissed);
    expect(polled[1].id, 'deploy-2');
    expect(polled[1].actionIndex, isNull);
    expect(await adapter.pollEventsAsync(), isEmpty);

    pendingEvents.add(<String, Object?>{
      'kind': NotificationEventKind.clicked.rawValue,
      'id': 'sync-ev',
      'actionIndex': null,
    });
    expect(client.pollEvents(), isEmpty); // triggers background poll
    await adapter.flushPending();
    final syncEvents = client.pollEvents();
    expect(syncEvents.length, 1);
    expect(syncEvents.single.id, 'sync-ev');
    await adapter.flushPending();

    expect(
      calls.map((c) => c.method),
      containsAll(<String>[
        'checkPermission',
        'requestPermission',
        'scheduleOrShow',
        'cancelNotification',
        'cancelAll',
        'pollEvents',
      ]),
    );
  });

  test('createFlutterNotificationsHost falls back gracefully on unsupported platforms and MissingPluginException', () async {
    // Unsupported platform (Linux/Windows) delegates directly to UnsupportedNotificationsAdapter.
    final linuxHost = createFlutterNotificationsHost(platformOverride: TargetPlatform.linux);
    final surface = nvSurfaceToken();
    const validReq = NotificationRequest(
      id: 'n-1',
      title: 'Title',
      body: 'Body',
      subtitle: null,
      tag: null,
      urgency: NotificationUrgency.normal,
      silent: false,
      actionLabels: <String>[],
    );

    expect(
      () => linuxHost.checkPermission(surface),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    await expectLater(
      linuxHost.requestPermission(surface),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(
      () => linuxHost.scheduleOrShow(surface, validReq),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(
      () => linuxHost.cancelNotification(surface, 'n-1'),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(
      () => linuxHost.cancelAll(surface),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(
      () => linuxHost.pollEvents(surface),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );

    // Supported platform (iOS) with MissingPluginException falls back cleanly to UnsupportedNotificationsAdapter.
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(methodChannel, (call) async {
      throw MissingPluginException('not registered');
    });

    final missingAdapter = FlutterNotificationsAdapter(platformOverride: TargetPlatform.iOS);
    await expectLater(
      missingAdapter.checkPermissionAsync(),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    await expectLater(
      missingAdapter.requestPermissionAsync(),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    await expectLater(
      missingAdapter.scheduleOrShowAsync(validReq),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    await expectLater(
      missingAdapter.cancelNotificationAsync('n-1'),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    await expectLater(
      missingAdapter.cancelAllAsync(),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    await expectLater(
      missingAdapter.pollEventsAsync(),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );

    // Once MissingPluginException is observed, sync calls fall back immediately without throwing async errors.
    expect(
      () => missingAdapter.checkPermissionSync(),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );

    // Unmocked TestDefaultBinaryMessenger (no handler registered) also falls back cleanly.
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(methodChannel, null);
    final unmockedAdapter = FlutterNotificationsAdapter(platformOverride: TargetPlatform.macOS);
    await expectLater(
      unmockedAdapter.requestPermissionAsync(),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(
      () => unmockedAdapter.pollEventsSync(),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
  });

  test('PlatformException status mapping and corrupted payload codec errors', () async {
    var mode = 'permDenied';
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(methodChannel, (call) async {
      switch (mode) {
        case 'permDenied':
          throw PlatformException(code: 'NV_${ModStatus.permissionDenied.code}', message: 'denied');
        case 'detached':
          throw PlatformException(code: 'NV_${ModStatus.nullHandle.code}', message: 'detached');
        case 'symbolic':
          throw PlatformException(code: 'UNAVAILABLE', message: 'unbundled');
        case 'badPerm':
          return 99;
        case 'tooManyEvents':
          return List<Map<String, Object?>>.generate(
            NvNotificationsPolicy.maxNotificationPendingEvents + 1,
            (i) => <String, Object?>{
              'kind': NotificationEventKind.dismissed.rawValue,
              'id': 'ev-$i',
              'actionIndex': null,
            },
          );
        case 'badActionIndex':
          return <Map<String, Object?>>[
            <String, Object?>{
              'kind': NotificationEventKind.clicked.rawValue,
              'id': 'ev-bad-act',
              'actionIndex': NvNotificationsPolicy.maxNotificationActionLabels,
            },
          ];
        default:
          return null;
      }
    });

    final adapter = FlutterNotificationsAdapter(platformOverride: TargetPlatform.android);
    const req = NotificationRequest(
      id: 'n-1',
      title: 'Title',
      body: 'Body',
      subtitle: null,
      tag: null,
      urgency: NotificationUrgency.normal,
      silent: false,
      actionLabels: <String>[],
    );

    mode = 'permDenied';
    await expectLater(
      adapter.scheduleOrShowAsync(req),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.permissionDenied.code)),
    );

    mode = 'detached';
    await expectLater(
      adapter.checkPermissionAsync(),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.nullHandle.code)),
    );

    mode = 'symbolic';
    await expectLater(
      adapter.requestPermissionAsync(),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );

    mode = 'badPerm';
    await expectLater(
      adapter.checkPermissionAsync(),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.codec.code)),
    );

    mode = 'tooManyEvents';
    await expectLater(
      adapter.pollEventsAsync(),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.codec.code)),
    );

    mode = 'badActionIndex';
    await expectLater(
      adapter.pollEventsAsync(),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.codec.code)),
    );
  });

  test('NvNotificationsPolicy validation rejects invalid requests client-side before channel calls', () async {
    var invoked = 0;
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(methodChannel, (call) async {
      invoked++;
      return null;
    });

    final adapter = FlutterNotificationsAdapter(platformOverride: TargetPlatform.android);

    await expectLater(
      adapter.scheduleOrShowAsync(NotificationRequest(
        id: 'x' * (NvNotificationsPolicy.maxNotificationIdBytes + 1),
        title: 'Title',
        body: 'Body',
        subtitle: null,
        tag: null,
        urgency: NotificationUrgency.normal,
        silent: false,
        actionLabels: const <String>[],
      )),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );

    await expectLater(
      adapter.scheduleOrShowAsync(NotificationRequest(
        id: 'ok-id',
        title: 'Title',
        body: 'Body',
        subtitle: null,
        tag: null,
        urgency: NotificationUrgency.normal,
        silent: false,
        actionLabels: List<String>.generate(
          NvNotificationsPolicy.maxNotificationActionLabels + 1,
          (i) => 'Act $i',
        ),
      )),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );

    await expectLater(
      adapter.scheduleOrShowAsync(const NotificationRequest(
        id: 'ok-id',
        title: '  \u200B  ',
        body: 'Body',
        subtitle: null,
        tag: null,
        urgency: NotificationUrgency.normal,
        silent: false,
        actionLabels: <String>[],
      )),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );

    await expectLater(
      adapter.cancelNotificationAsync('bad id'),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );

    // Newly single-sourced policy byte caps enforced client-side before channel calls.
    await expectLater(
      adapter.scheduleOrShowAsync(NotificationRequest(
        id: 'ok-id',
        title: 't' * (NvNotificationsPolicy.maxNotificationTitleBytes + 1),
        body: 'Body',
        subtitle: null,
        tag: null,
        urgency: NotificationUrgency.normal,
        silent: false,
        actionLabels: const <String>[],
      )),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );
    await expectLater(
      adapter.scheduleOrShowAsync(NotificationRequest(
        id: 'ok-id',
        title: 'Title',
        body: 'b' * (NvNotificationsPolicy.maxNotificationBodyBytes + 1),
        subtitle: null,
        tag: null,
        urgency: NotificationUrgency.normal,
        silent: false,
        actionLabels: const <String>[],
      )),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );
    await expectLater(
      adapter.scheduleOrShowAsync(NotificationRequest(
        id: 'ok-id',
        title: 'Title',
        body: 'Body',
        subtitle: null,
        tag: null,
        urgency: NotificationUrgency.normal,
        silent: false,
        actionLabels: <String>['l' * (NvNotificationsPolicy.maxNotificationActionLabelBytes + 1)],
      )),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );

    expect(invoked, 0);
  });

  test('pollEventsSync followed immediately by pollEventsAsync preserves strict FIFO ordering', () async {
    var callNum = 0;
    final firstPollGate = Completer<List<Map<String, Object?>>>();

    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(methodChannel, (call) async {
      if (call.method == 'pollEvents') {
        callNum += 1;
        if (callNum == 1) {
          return firstPollGate.future;
        }
        return <Map<String, Object?>>[
          <String, Object?>{
            'kind': NotificationEventKind.clicked.rawValue,
            'id': 'ev-2',
            'actionIndex': null,
          },
        ];
      }
      return null;
    });

    final adapter = FlutterNotificationsAdapter(platformOverride: TargetPlatform.iOS);
    // Start background sync poll (returns empty synchronously, leaves call #1 in flight).
    expect(adapter.pollEventsSync(), isEmpty);
    // Immediately call pollEventsAsync BEFORE call #1 completes.
    final asyncFuture = adapter.pollEventsAsync();

    // Yield microtasks so pollEventsAsync is queued behind call #1 — call #2 must NOT have fired yet.
    await Future<void>.delayed(Duration.zero);
    expect(callNum, 1);

    // Complete call #1 with ev-1; pollEventsAsync must drain [ev-1, ev-2] in strict FIFO order.
    firstPollGate.complete(<Map<String, Object?>>[
      <String, Object?>{
        'kind': NotificationEventKind.clicked.rawValue,
        'id': 'ev-1',
        'actionIndex': 0,
      },
    ]);
    final ordered = await asyncFuture;
    expect(callNum, 2);
    expect(ordered.map((e) => e.id).toList(), <String>['ev-1', 'ev-2']);
    expect(ordered.first.actionIndex, 0);
    await adapter.flushPending();
  });

  test('cold-start MissingPluginException on sync methods routes cleanly without prior async call', () async {
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(methodChannel, (call) async {
      throw MissingPluginException('plugin not registered');
    });

    // 1. Fresh adapter with default UnsupportedNotificationsAdapter: first sync call reports
    //    MissingPluginException -> Unsupported via onAsyncError (never unhandled) and latches
    //    unavailable mode so subsequent sync calls throw DirectException(unsupported) synchronously.
    final asyncErrors = <Object>[];
    final coldUnsupported = FlutterNotificationsAdapter(
      platformOverride: TargetPlatform.android,
      onAsyncError: (err, _) => asyncErrors.add(err),
    );
    expect(coldUnsupported.checkPermissionSync(), NotificationPermission.notDetermined);
    await coldUnsupported.flushPending();
    expect(asyncErrors.length, 1);
    expect(
      asyncErrors.single,
      isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code),
    );
    expect(
      () => coldUnsupported.checkPermissionSync(),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );

    // 2. Fresh adapter with stateful fallback: cold-start sync calls replay cleanly into fallback.
    final memFallback = InMemoryNotificationsAdapter(initialPermission: NotificationPermission.granted);
    final coldFallback = FlutterNotificationsAdapter(
      platformOverride: TargetPlatform.iOS,
      fallback: memFallback,
    );
    const req = NotificationRequest(
      id: 'cold-1',
      title: 'Cold Start',
      body: 'Delivered to fallback',
      subtitle: null,
      tag: null,
      urgency: NotificationUrgency.normal,
      silent: false,
      actionLabels: <String>[],
    );
    coldFallback.scheduleOrShowSync(req);
    await coldFallback.flushPending();
    expect(memFallback.activeNotifications.map((n) => n.id).toList(), <String>['cold-1']);
    // Subsequent sync call hits fallback synchronously.
    expect(coldFallback.checkPermissionSync(), NotificationPermission.granted);
  });
}
