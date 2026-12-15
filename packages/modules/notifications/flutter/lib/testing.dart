/// Test support for apps using `nativeview_notifications_flutter` (no `flutter_test` dependency).
library;


import 'package:flutter/services.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_notifications_dart/web.dart';

import 'src/codec.dart';

T _decodeExact<T>(Object? raw, T Function(WireReader reader) decode) {
  final reader = WireReader(raw! as Uint8List);
  final value = decode(reader);
  reader.requireEnd();
  return value;
}

Uint8List _wire(void Function(WireWriter writer) encode) => encodeNotificationsWire(encode);

/// Stand-in for the native plugin in widget and unit tests: decodes every
/// `io.github.nativeview.notifications/host` call with the generated wire codec, runs it against
/// an [InMemoryNotificationsAdapter], and wire-encodes the reply the way the Android and Darwin
/// plugins do. Install [handle] with `setMockMethodCallHandler`.
base class InMemoryNotificationsChannel {
  InMemoryNotificationsChannel({NotificationPermission permission = NotificationPermission.granted})
      : memory = InMemoryNotificationsAdapter(initialPermission: permission);

  final InMemoryNotificationsAdapter memory;
  final List<MethodCall> calls = <MethodCall>[];

  /// Raw replies returned instead of the in-memory result, per method.
  final Map<String, Object? Function(Object? args)> overrides = <String, Object? Function(Object?)>{};

  List<String> get methods => calls.map((c) => c.method).toList(growable: false);

  /// MethodChannel handler; host errors become `NV_<status>` [PlatformException]s.
  Future<Object?> handle(MethodCall call) async {
    calls.add(call);
    final args = call.arguments;
    final override = overrides[call.method];
    if (override != null) return override(args);
    try {
      return await _dispatch(call.method, args);
    } on DirectException catch (e) {
      throw PlatformException(code: 'NV_${e.statusCode}', message: e.message);
    }
  }

  Future<Object?> _dispatch(String method, Object? args) async {
    switch (method) {
      case 'capabilities':
        return _wire(memory.capabilitiesSync().encodeWire);
      case 'checkPermission':
        return memory.checkPermissionSync().rawValue;
      case 'requestPermission':
        return (await memory.requestPermissionAsync()).rawValue;
      case 'scheduleOrShow':
        memory.scheduleOrShowSync(_decodeExact(args, NotificationRequest.decodeWire));
      case 'cancelNotification':
        memory.cancelNotificationSync(args! as String);
      case 'cancelAll':
        memory.cancelAllSync();
      case 'cancelAllPackage':
        memory.cancelAllPackageSync();
      case 'listPending':
        return <Uint8List>[for (final p in memory.listPendingSync()) _wire(p.encodeWire)];
      case 'listDelivered':
        return memory.listDeliveredSync();
      case 'upsertChannel':
        memory.upsertChannelSync(_decodeExact(args, NotificationChannelSpec.decodeWire));
      case 'deleteChannel':
        memory.deleteChannelSync(args! as String);
      case 'setBadgeCount':
        memory.setBadgeCountSync(args as int?);
      case 'setForegroundPresentation':
        memory.setForegroundPresentationSync(_decodeExact(args, ForegroundPresentation.decodeWire));
      case 'registerPush':
        final reg = await memory.registerPushAsync(_decodeExact(args, PushRegisterConfig.decodeWire));
        return _wire(reg.encodeWire);
      case 'unregisterPush':
        await memory.unregisterPushAsync();
      case 'currentPushRegistration':
        final reg = memory.currentPushRegistrationSync();
        return reg == null ? null : _wire(reg.encodeWire);
      case 'pollEvents':
        return <Uint8List>[for (final e in memory.pollEventsSync()) _wire(e.encodeWire)];
      case 'pollPushMessages':
        return <Uint8List>[for (final m in memory.pollPushMessagesSync()) _wire(m.encodeWire)];
      default:
        throw MissingPluginException('unknown $method');
    }
    return null;
  }
}
