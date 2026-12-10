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
    final req = notificationRequest(
      'deploy-1',
      'Deploy Ready',
      body: 'All targets succeeded',
      subtitle: 'Production',
      tag: 'deploys',
      urgency: NotificationUrgency.critical,
      silent: true,
      actions: <NotificationAction>[
        notificationButton('open', 'Open'),
        notificationTextInput('reply', 'Reply', placeholder: 'Message'),
      ],
    );
    await adapter.scheduleOrShowAsync(req);
    expect(active['deploy-1']?['title'], 'Deploy Ready');
    expect(active['deploy-1']?['subtitle'], 'Production');
    expect(active['deploy-1']?['tag'], 'deploys');
    expect(active['deploy-1']?['urgency'], NotificationUrgency.critical.rawValue);
    expect(active['deploy-1']?['silent'], isTrue);
    expect(active['deploy-1']?['actions'], <Map<String, Object?>>[
      <String, Object?>{
        'id': 'open',
        'label': 'Open',
        'kind': NotificationActionKind.button.rawValue,
        'destructive': false,
        'foreground': true,
        'inputPlaceholder': null,
        'submitLabel': null,
      },
      <String, Object?>{
        'id': 'reply',
        'label': 'Reply',
        'kind': NotificationActionKind.textInput.rawValue,
        'destructive': false,
        'foreground': false,
        'inputPlaceholder': 'Message',
        'submitLabel': 'Send',
      },
    ]);

    client.scheduleOrShow(notificationRequest(
      'deploy-2',
      'Second Alert',
      body: 'Body 2',
      urgency: NotificationUrgency.low,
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
      <String, Object?>{
        'kind': NotificationEventKind.clicked.rawValue,
        'id': 'deploy-1',
        'actionIndex': 1,
        'actionId': 'reply',
      },
      <String, Object?>{
        'kind': NotificationEventKind.replied.rawValue,
        'id': 'deploy-1',
        'actionIndex': 1,
      },
      <String, Object?>{
        'kind': NotificationEventKind.dismissed.rawValue,
        'id': 'deploy-2',
        'actionIndex': 2,
        'actionId': 'stale',
      },
    ]);
    final polled = await adapter.pollEventsAsync();
    expect(polled.map((e) => e.kind), <NotificationEventKind>[
      NotificationEventKind.clicked,
      NotificationEventKind.replied,
      NotificationEventKind.dismissed,
    ]);
    expect(polled.map((e) => e.id), <String>['deploy-1', 'deploy-1', 'deploy-2']);
    expect(polled.map((e) => e.actionIndex), <int?>[1, 1, null]);
    expect(polled.map((e) => e.actionId), <String?>['reply', null, null]);
    expect(polled.every((e) => !e.isRemote && e.data.isEmpty), isTrue);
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
    final validReq = notificationRequest(
      'n-1',
      'Title',
      body: 'Body',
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
        case 'badActionId':
          return <Map<String, Object?>>[
            <String, Object?>{
              'kind': NotificationEventKind.clicked.rawValue,
              'id': 'ev-bad-act-id',
              'actionIndex': 0,
              'actionId': 'has space',
            },
          ];
        case 'nonStringActionId':
          return <Map<String, Object?>>[
            <String, Object?>{
              'kind': NotificationEventKind.clicked.rawValue,
              'id': 'ev-bad-act-id',
              'actionIndex': 0,
              'actionId': 7,
            },
          ];
        case 'badActionIndex':
          return <Map<String, Object?>>[
            <String, Object?>{
              'kind': NotificationEventKind.clicked.rawValue,
              'id': 'ev-bad-act',
              'actionIndex': NvNotificationsPolicy.maxNotificationActions,
            },
          ];
        default:
          return null;
      }
    });

    final adapter = FlutterNotificationsAdapter(platformOverride: TargetPlatform.android);
    final req = notificationRequest(
      'n-1',
      'Title',
      body: 'Body',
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

    for (final m in <String>['badActionIndex', 'badActionId', 'nonStringActionId']) {
      mode = m;
      await expectLater(
        adapter.pollEventsAsync(),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.codec.code)),
        reason: m,
      );
    }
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
      adapter.scheduleOrShowAsync(notificationRequest(
        'x' * (NvNotificationsPolicy.maxNotificationIdBytes + 1),
        'Title',
        body: 'Body',
      )),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );

    await expectLater(
      adapter.scheduleOrShowAsync(notificationRequest(
        'ok-id',
        'Title',
        body: 'Body',
        actions: List<NotificationAction>.generate(
          NvNotificationsPolicy.maxNotificationActions + 1,
          (i) => notificationButton('act-$i', 'Act $i'),
        ),
      )),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );

    await expectLater(
      adapter.scheduleOrShowAsync(notificationRequest(
        'ok-id',
        '  \u200B  ',
        body: 'Body',
      )),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );

    await expectLater(
      adapter.cancelNotificationAsync('bad id'),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );

    // Newly single-sourced policy byte caps enforced client-side before channel calls.
    await expectLater(
      adapter.scheduleOrShowAsync(notificationRequest(
        'ok-id',
        't' * (NvNotificationsPolicy.maxNotificationTitleBytes + 1),
        body: 'Body',
      )),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );
    await expectLater(
      adapter.scheduleOrShowAsync(notificationRequest(
        'ok-id',
        'Title',
        body: 'b' * (NvNotificationsPolicy.maxNotificationBodyBytes + 1),
      )),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );
    await expectLater(
      adapter.scheduleOrShowAsync(notificationRequest(
        'ok-id',
        'Title',
        body: 'Body',
        actions: <NotificationAction>[notificationButton('long', 'l' * (NvNotificationsPolicy.maxNotificationActionLabelBytes + 1))],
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
    final req = notificationRequest(
      'cold-1',
      'Cold Start',
      body: 'Delivered to fallback',
    );
    coldFallback.scheduleOrShowSync(req);
    await coldFallback.flushPending();
    expect(memFallback.activeNotifications.map((n) => n.id).toList(), <String>['cold-1']);
    // Subsequent sync call hits fallback synchronously.
    expect(coldFallback.checkPermissionSync(), NotificationPermission.granted);
  });

  test('v2 methods not yet bridged report Unsupported on native platforms and delegate to fallback otherwise', () async {
    var invoked = 0;
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(methodChannel, (call) async {
      invoked++;
      return null;
    });
    final unsupported =
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code));
    final invalid =
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code));

    final native = FlutterNotificationsAdapter(platformOverride: TargetPlatform.android);
    final caps = native.capabilitiesSync();
    expect(caps.supportsActionButtons, isTrue);
    expect(caps.maxActions, NvNotificationsPolicy.maxNotificationActions);
    expect(caps.supportsRemotePush, isFalse);
    expect(() => native.listPendingSync(), unsupported);
    expect(() => native.listDeliveredSync(), unsupported);
    expect(() => native.upsertChannelSync(notificationChannel('ops', 'Ops')), unsupported);
    expect(() => native.deleteChannelSync('ops'), unsupported);
    expect(() => native.setBadgeCountSync(3), unsupported);
    expect(() => native.setForegroundPresentationSync(foregroundPresentationAll), unsupported);
    await expectLater(native.registerPushAsync(pushRegisterConfig()), unsupported);
    await expectLater(native.unregisterPushAsync(), unsupported);
    expect(native.currentPushRegistrationSync(), isNull);
    expect(native.pollPushMessagesSync(), isEmpty);
    // Validation still runs first.
    expect(() => native.deleteChannelSync('bad id'), invalid);
    expect(() => native.setBadgeCountSync(-1), invalid);
    await expectLater(native.registerPushAsync(pushRegisterConfig(vapidPublicKey: '')), invalid);
    expect(invoked, 0);

    final mem = InMemoryNotificationsAdapter(initialPermission: NotificationPermission.granted);
    final web = FlutterNotificationsAdapter(platformOverride: TargetPlatform.linux, fallback: mem);
    final host = DartNotificationsHost(adapter: web);
    final client = NotificationsClient(host);
    expect(client.capabilities().supportsChannels, isTrue);
    client.upsertChannel(notificationChannel('ops', 'Ops'));
    expect(mem.channels.single.id, 'ops');
    client.setBadgeCount(4);
    expect(mem.badgeCount, 4);
    client.setForegroundPresentation(foregroundPresentationSuppressed);
    expect(mem.foregroundPresentation.playSound, isFalse);
    expect((await client.registerPush(pushRegisterConfig())).token, 'memory-push-token-1');
    expect(client.currentPushRegistration(), isNotNull);
    await client.unregisterPush();
    expect(client.currentPushRegistration(), isNull);
    client.scheduleOrShow(notificationRequest(
      'mem-1',
      'Fallback',
      url: '/inbox',
      actions: <NotificationAction>[notificationButton('open', 'Open')],
    ));
    expect(client.listDelivered(), <String>['mem-1']);
    expect(client.listPending(), isEmpty);
    mem.simulateClick('mem-1', actionIndex: 0);
    final ev = client.pollEvents().single;
    expect(ev.actionId, 'open');
    expect(ev.url, '/inbox');
    expect(client.pollPushMessages(), isEmpty);
    client.deleteChannel('ops');
    expect(mem.channels, isEmpty);
    expect(invoked, 0);
  });
}
