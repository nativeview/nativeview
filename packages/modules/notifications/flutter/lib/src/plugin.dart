/// Flutter [NotificationsPlatformAdapter] bridging `io.github.nativeview.notifications/host`
/// directly to `NativeViewNotificationsAppleCore` (iOS/macOS) and `AndroidNotificationsHost`
/// (Android), with fallback to [UnsupportedNotificationsAdapter] on unsupported platforms or when
/// the native plugin is unavailable.
///
/// Pure Flutter / Dart (zero `dart:ffi` imports), safe on Flutter Web.
library;

import 'dart:async';

import 'package:flutter/foundation.dart' show TargetPlatform, defaultTargetPlatform, kIsWeb;
import 'package:flutter/services.dart';
import 'package:nativeview_flutter/platform_errors.dart' show nvMapPlatformException, nvServicesBindingReady;
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_notifications_dart/web.dart';

import 'codec.dart';
import 'events.dart';
import 'poll_buffer.dart';

/// Default Flutter MethodChannel name for the native notifications plugin.
const String nvNotificationsFlutterChannelName = 'io.github.nativeview.notifications/host';

/// Callback observing asynchronous notification channel errors dispatched from sync adapter methods.
typedef NotificationsAsyncErrorHandler = void Function(Object error, StackTrace stackTrace);

bool _isNativePluginPlatform(TargetPlatform platform) =>
    !kIsWeb &&
    (platform == TargetPlatform.android ||
        platform == TargetPlatform.iOS ||
        platform == TargetPlatform.macOS);

void _ignore(Object? _) {}

/// Flutter [NotificationsPlatformAdapter] over `MethodChannel('io.github.nativeview.notifications/host')`.
///
/// - On Android, iOS, and macOS, invokes the native platform plugin. Every spec struct crosses the
///   channel as its generated wire encoding; decoded host values are re-checked against
///   [NvNotificationsPolicy].
/// - On unsupported platforms (Web, Linux, Windows) or when the plugin throws
///   [MissingPluginException], delegates to [fallback] ([UnsupportedNotificationsAdapter] by default).
/// - Prefer the `*Async` methods. The synchronous [NotificationsPlatformAdapter] methods cannot
///   await a [MethodChannel]: reads return the last value fetched by [primeCache] or an earlier
///   call and refresh it in the background; writes validate synchronously and dispatch in the
///   background (errors go to [onAsyncError]; [flushPending] awaits them).
/// - `pollEvents` / `pollPushMessages` calls are serialized so records are delivered exactly once
///   in FIFO order across sync and async callers.
/// - [clicked], [dismissed], [pushTokenChanged], and [pushReceived] stream push events from the
///   native plugin's [EventChannel] (the fallback's streams without the plugin).
///   `DartNotificationsHost.attachEventSink` forwards them to the NativeView runtime.
final class FlutterNotificationsAdapter implements NotificationsPlatformAdapter {
  FlutterNotificationsAdapter({
    MethodChannel channel = const MethodChannel(nvNotificationsFlutterChannelName),
    EventChannel eventChannel = const EventChannel(nvNotificationsFlutterEventsChannelName),
    NotificationsPlatformAdapter fallback = const UnsupportedNotificationsAdapter(),
    TargetPlatform? platformOverride,
    this.onAsyncError,
  })  : _channel = channel,
        _eventChannel = eventChannel,
        _fallback = fallback,
        _platformOverride = platformOverride;

  final MethodChannel _channel;
  final EventChannel _eventChannel;
  late final NotificationsEventStream _events = NotificationsEventStream(
    _eventChannel,
    onToken: (registration) => _cachedRegistration = registration,
    onUnroutableError: (error, st) => onAsyncError?.call(error, st),
    onMissingPlugin: _markPluginUnavailable,
  );
  final NotificationsPlatformAdapter _fallback;
  final TargetPlatform? _platformOverride;

  /// Optional observer for asynchronous channel failures triggered from sync adapter methods.
  final NotificationsAsyncErrorHandler? onAsyncError;

  final Set<Future<void>> _pendingCalls = <Future<void>>{};
  final PollBuffer<NotificationEventRecord> _eventBuffer = PollBuffer<NotificationEventRecord>();
  final PollBuffer<PushMessageRecord> _pushBuffer = PollBuffer<PushMessageRecord>();
  NotificationsCapabilities _cachedCapabilities = notificationsCapabilities();
  NotificationPermission _cachedPermission = NotificationPermission.notDetermined;
  List<PendingNotificationInfo> _cachedPending = const <PendingNotificationInfo>[];
  List<String> _cachedDelivered = const <String>[];
  PushRegistration? _cachedRegistration;
  bool _pluginUnavailable = false;
  bool _pluginConfirmed = false;
  bool _probed = false;
  final StreamController<void> _pluginLost = StreamController<void>.broadcast(sync: true);

  /// Underlying [MethodChannel] (`io.github.nativeview.notifications/host` by default).
  MethodChannel get channel => _channel;

  /// Maps a Flutter [PlatformException] (`NV_<status>` or symbolic code) back to [DirectException].
  static DirectException mapPlatformException(PlatformException e) => nvMapPlatformException(e);

  bool get _isSupportedPlatform =>
      _isNativePluginPlatform(_platformOverride ?? defaultTargetPlatform);

  bool get _canUseChannel =>
      _isSupportedPlatform && !_pluginUnavailable && nvServicesBindingReady();

  // ---- Push event streams -------------------------------------------------------------------

  /// Latches a missing native plugin: later calls use the fallback, and live listeners move from
  /// the EventChannel to the fallback's streams.
  void _markPluginUnavailable() {
    if (_pluginUnavailable) return;
    _pluginUnavailable = true;
    _pluginLost.add(null);
  }

  /// [native] while the plugin is usable, [fallback] otherwise. A listener bound to [native] is
  /// rebound to [fallback] once the plugin turns out to be missing. Flutter's EventChannel only
  /// logs a missing plugin, so the first native listener probes it with a `capabilities` call.
  Stream<T> _live<T>(Stream<T> Function() native, Stream<T> Function() fallback) =>
      Stream<T>.multi((listener) {
        StreamSubscription<T>? sub;
        StreamSubscription<void>? lost;
        void bind(Stream<T> source) {
          sub = source.listen(listener.addSync, onError: listener.addErrorSync, onDone: listener.closeSync);
          if (listener.isPaused) sub!.pause();
        }

        if (_canUseChannel) {
          bind(native());
          lost = _pluginLost.stream.listen((_) {
            unawaited(lost?.cancel());
            lost = null;
            unawaited(sub?.cancel());
            bind(fallback());
          });
          if (!_pluginConfirmed && !_probed) {
            _probed = true;
            _trackBackground(capabilitiesAsync().then<void>(_ignore));
          }
        } else {
          bind(fallback());
        }
        listener
          ..onCancel = () {
            unawaited(lost?.cancel());
            return sub?.cancel();
          }
          ..onPause = () {
            sub?.pause();
          }
          ..onResume = () {
            sub?.resume();
          };
      }, isBroadcast: true);

  /// Notification body clicks, action taps, and inline replies.
  @override
  Stream<NotificationsClickedEvent> get clicked => _live(() => _events.clicked, () => _fallback.clicked);

  /// Notification dismissals.
  @override
  Stream<NotificationsDismissedEvent> get dismissed => _live(() => _events.dismissed, () => _fallback.dismissed);

  /// Push token registrations and rotations. Every new listener first receives the latest
  /// registration (retained until [unregisterPushAsync]). Also refreshes the registration returned
  /// by [currentPushRegistrationSync].
  @override
  Stream<NotificationsPushTokenChangedEvent> get pushTokenChanged =>
      _live(() => _events.pushTokenChanged, () => _fallback.pushTokenChanged);

  /// Remote push payloads received in the foreground or woken in the background.
  @override
  Stream<NotificationsPushReceivedEvent> get pushReceived =>
      _live(() => _events.pushReceived, () => _fallback.pushReceived);

  // ---- Channel plumbing ---------------------------------------------------------------------

  Future<T> _invokeChannel<T>(
    Future<T> Function() op,
    FutureOr<T> Function() onUnavailable,
  ) async {
    if (!_isSupportedPlatform || !nvServicesBindingReady()) {
      return await onUnavailable();
    }
    try {
      final value = await op();
      _pluginConfirmed = true;
      return value;
    } on MissingPluginException {
      _markPluginUnavailable();
      return await onUnavailable();
    } on PlatformException catch (e) {
      throw nvMapPlatformException(e);
    }
  }

  /// Invokes [method] with [args], decoding the raw reply with [decode]; delegates to [fallback]
  /// when the native plugin is unavailable.
  Future<T> _invoke<T>(
    String method,
    Object? args,
    T Function(Object? raw) decode,
    FutureOr<T> Function() fallback,
  ) =>
      _invokeChannel<T>(
        () async => decode(await _channel.invokeMethod<Object?>(method, args)),
        fallback,
      );

  Future<void> _invokeVoid(String method, Object? args, FutureOr<void> Function() fallback) =>
      _invoke<void>(method, args, _ignore, fallback);

  void _trackBackground(Future<void> op) {
    late final Future<void> tracked;
    tracked = op.then<void>(
      (_) => _pendingCalls.remove(tracked),
      onError: (Object err, StackTrace st) {
        _pendingCalls.remove(tracked);
        onAsyncError?.call(err, st);
      },
    );
    _pendingCalls.add(tracked);
    unawaited(tracked);
  }

  /// Synchronous read: delegates to [fallback] without the plugin, otherwise returns [cached] and
  /// refreshes it in the background.
  T _syncRead<T>(T cached, Future<Object?> Function() refresh, T Function() fallback) {
    if (!_canUseChannel) return fallback();
    _trackBackground(refresh().then<void>(_ignore));
    return cached;
  }

  /// Synchronous write of an already validated value: runs [fallback] without the plugin,
  /// otherwise dispatches [send] in the background.
  void _syncWrite(Future<void> Function() send, void Function() fallback) {
    if (!_canUseChannel) {
      fallback();
      return;
    }
    _trackBackground(send());
  }

  /// Hydrates the capability, permission, and push registration caches read by the sync methods.
  Future<void> primeCache() async {
    await Future.wait<Object?>(<Future<Object?>>[
      capabilitiesAsync(),
      checkPermissionAsync(),
      currentPushRegistrationAsync(),
    ]);
  }

  /// Waits for all in-flight channel calls dispatched from synchronous methods to settle.
  Future<void> flushPending() async {
    while (_pendingCalls.isNotEmpty) {
      await Future.wait<void>(List<Future<void>>.of(_pendingCalls));
    }
  }

  // ---- Capabilities & permission ------------------------------------------------------------

  /// Queries the native capabilities and updates the [capabilitiesSync] cache.
  Future<NotificationsCapabilities> capabilitiesAsync() async => _cachedCapabilities =
      await _invoke('capabilities', null, _decodeCapabilities, _fallback.capabilitiesSync);

  static NotificationsCapabilities _decodeCapabilities(Object? raw) =>
      decodeNotificationsWire(raw, NotificationsCapabilities.decodeWire, 'capabilities');

  /// Queries OS notification permission and updates the [checkPermissionSync] cache.
  Future<NotificationPermission> checkPermissionAsync() async => _cachedPermission = await _invoke(
        'checkPermission',
        null,
        (raw) => decodeNotificationPermission(raw, 'checkPermission'),
        _fallback.checkPermissionSync,
      );

  @override
  Future<NotificationPermission> requestPermissionAsync() async =>
      _cachedPermission = await _invoke(
        'requestPermission',
        null,
        (raw) => decodeNotificationPermission(raw, 'requestPermission'),
        _fallback.requestPermissionAsync,
      );

  /// Capabilities from the last [capabilitiesAsync] / [primeCache] (all features off before).
  @override
  NotificationsCapabilities capabilitiesSync() =>
      _syncRead(_cachedCapabilities, capabilitiesAsync, _fallback.capabilitiesSync);

  @override
  NotificationPermission checkPermissionSync() =>
      _syncRead(_cachedPermission, checkPermissionAsync, _fallback.checkPermissionSync);

  // ---- Posting & cancellation ---------------------------------------------------------------

  Future<void> _sendRequest(NotificationRequest clean) => _invokeVoid(
        'scheduleOrShow',
        encodeNotificationsWire(clean.encodeWire),
        () => _fallback.scheduleOrShowSync(clean),
      );

  Future<void> _sendCancel(String id) =>
      _invokeVoid('cancelNotification', id, () => _fallback.cancelNotificationSync(id));

  Future<void> _sendCancelAll() => _invokeVoid('cancelAll', null, _fallback.cancelAllSync);

  Future<void> _sendCancelAllPackage() =>
      _invokeVoid('cancelAllPackage', null, _fallback.cancelAllPackageSync);

  /// Validates, sanitizes, and displays or schedules [request].
  Future<void> scheduleOrShowAsync(NotificationRequest request) async =>
      _sendRequest(sanitizeNotificationRequest(request));

  /// Validates [id] and cancels that pending or delivered notification.
  Future<void> cancelNotificationAsync(String id) async {
    validateNotificationId(id);
    return _sendCancel(id);
  }

  /// Cancels every pending, delivered, and live notification owned by this notifications module.
  Future<void> cancelAllAsync() => _sendCancelAll();

  /// Explicitly cancels every notification across the entire application package/bundle.
  Future<void> cancelAllPackageAsync() => _sendCancelAllPackage();

  @override
  void scheduleOrShowSync(NotificationRequest request) {
    final clean = sanitizeNotificationRequest(request);
    _syncWrite(() => _sendRequest(clean), () => _fallback.scheduleOrShowSync(clean));
  }

  @override
  void cancelNotificationSync(String id) {
    validateNotificationId(id);
    _syncWrite(() => _sendCancel(id), () => _fallback.cancelNotificationSync(id));
  }

  @override
  void cancelAllSync() => _syncWrite(_sendCancelAll, _fallback.cancelAllSync);

  @override
  void cancelAllPackageSync() =>
      _syncWrite(_sendCancelAllPackage, _fallback.cancelAllPackageSync);

  // ---- Pending & delivered listings ---------------------------------------------------------

  /// Lists scheduled, not-yet-delivered notifications and updates the [listPendingSync] cache.
  Future<List<PendingNotificationInfo>> listPendingAsync() async => _cachedPending = await _invoke(
        'listPending',
        null,
        (raw) => decodeNotificationsWireList(
          raw,
          PendingNotificationInfo.decodeWire,
          'listPending',
          maxItems: NvNotificationsPolicy.maxNotificationPendingList,
          validate: validatePendingNotification,
        ),
        _fallback.listPendingSync,
      );

  /// Lists delivered notification ids and updates the [listDeliveredSync] cache.
  Future<List<String>> listDeliveredAsync() async => _cachedDelivered = await _invoke(
        'listDelivered',
        null,
        decodeNotificationIds,
        _fallback.listDeliveredSync,
      );

  @override
  List<PendingNotificationInfo> listPendingSync() =>
      _syncRead(_cachedPending, listPendingAsync, _fallback.listPendingSync);

  @override
  List<String> listDeliveredSync() =>
      _syncRead(_cachedDelivered, listDeliveredAsync, _fallback.listDeliveredSync);

  // ---- Channels, badge, foreground presentation ---------------------------------------------

  Future<void> _sendChannel(NotificationChannelSpec clean) => _invokeVoid(
        'upsertChannel',
        encodeNotificationsWire(clean.encodeWire),
        () => _fallback.upsertChannelSync(clean),
      );

  Future<void> _sendDeleteChannel(String channelId) => _invokeVoid(
        'deleteChannel',
        channelId,
        () => _fallback.deleteChannelSync(channelId),
      );

  Future<void> _sendBadge(int? count) =>
      _invokeVoid('setBadgeCount', count, () => _fallback.setBadgeCountSync(count));

  Future<void> _sendPresentation(ForegroundPresentation policy) => _invokeVoid(
        'setForegroundPresentation',
        encodeNotificationsWire(policy.encodeWire),
        () => _fallback.setForegroundPresentationSync(policy),
      );

  /// Validates, sanitizes (single-line `name` and `description`, blank description dropped), and
  /// creates or updates [channel].
  Future<void> upsertChannelAsync(NotificationChannelSpec channel) async =>
      _sendChannel(sanitizeNotificationChannel(channel));

  /// Validates [channelId] and deletes that channel.
  Future<void> deleteChannelAsync(String channelId) async {
    validateNotificationChannelId(channelId);
    return _sendDeleteChannel(channelId);
  }

  /// Sets (or clears with `null` / `0`) the app icon badge.
  Future<void> setBadgeCountAsync(int? count) async {
    validateNotificationBadge(count);
    return _sendBadge(count);
  }

  /// Configures how notifications are presented while the app is in the foreground.
  Future<void> setForegroundPresentationAsync(ForegroundPresentation policy) =>
      _sendPresentation(policy);

  @override
  void upsertChannelSync(NotificationChannelSpec channel) {
    final clean = sanitizeNotificationChannel(channel);
    _syncWrite(() => _sendChannel(clean), () => _fallback.upsertChannelSync(clean));
  }

  @override
  void deleteChannelSync(String channelId) {
    validateNotificationChannelId(channelId);
    _syncWrite(() => _sendDeleteChannel(channelId), () => _fallback.deleteChannelSync(channelId));
  }

  @override
  void setBadgeCountSync(int? count) {
    validateNotificationBadge(count);
    _syncWrite(() => _sendBadge(count), () => _fallback.setBadgeCountSync(count));
  }

  @override
  void setForegroundPresentationSync(ForegroundPresentation policy) => _syncWrite(
        () => _sendPresentation(policy),
        () => _fallback.setForegroundPresentationSync(policy),
      );

  // ---- Remote push --------------------------------------------------------------------------

  static PushRegistration _decodeRegistration(Object? raw, String what) => decodeNotificationsWire(
        raw,
        PushRegistration.decodeWire,
        what,
        validate: validatePushRegistration,
      );

  @override
  Future<PushRegistration> registerPushAsync(PushRegisterConfig config) async {
    validatePushRegisterConfig(config);
    final registration = await _invoke(
      'registerPush',
      encodeNotificationsWire(config.encodeWire),
      (raw) => _decodeRegistration(raw, 'registerPush'),
      () => _fallback.registerPushAsync(config),
    );
    _cachedRegistration = registration;
    return registration;
  }

  @override
  Future<void> unregisterPushAsync() async {
    await _invokeVoid('unregisterPush', null, _fallback.unregisterPushAsync);
    _cachedRegistration = null;
    _events.clearRetainedRegistration();
  }

  /// Reads the active push registration and updates the [currentPushRegistrationSync] cache.
  Future<PushRegistration?> currentPushRegistrationAsync() async =>
      _cachedRegistration = await _invoke(
        'currentPushRegistration',
        null,
        (raw) => raw == null ? null : _decodeRegistration(raw, 'currentPushRegistration'),
        _fallback.currentPushRegistrationSync,
      );

  @override
  PushRegistration? currentPushRegistrationSync() => _syncRead(
        _cachedRegistration,
        currentPushRegistrationAsync,
        _fallback.currentPushRegistrationSync,
      );

  // ---- Polling ------------------------------------------------------------------------------

  Future<List<NotificationEventRecord>> _fetchEvents() => _invoke(
        'pollEvents',
        null,
        (raw) => decodeNotificationsWireList(
          raw,
          NotificationEventRecord.decodeWire,
          'pollEvents',
          maxItems: NvNotificationsPolicy.maxNotificationPendingEvents,
          validate: validateNotificationEvent,
        ),
        _fallback.pollEventsSync,
      );

  Future<List<PushMessageRecord>> _fetchPushMessages() => _invoke(
        'pollPushMessages',
        null,
        (raw) => decodeNotificationsWireList(
          raw,
          PushMessageRecord.decodeWire,
          'pollPushMessages',
          maxItems: NvNotificationsPolicy.maxNotificationPendingEvents,
          validate: validatePushMessage,
        ),
        _fallback.pollPushMessagesSync,
      );

  /// Drains queued click, reply, and dismiss events in FIFO order (records buffered by an earlier
  /// [pollEventsSync] first).
  Future<List<NotificationEventRecord>> pollEventsAsync() => _eventBuffer.drainAsync(_fetchEvents);

  /// Drains queued inbound remote push messages in FIFO order.
  Future<List<PushMessageRecord>> pollPushMessagesAsync() =>
      _pushBuffer.drainAsync(_fetchPushMessages);

  /// Returns the events buffered by the previous call and fetches the next batch in the background.
  @override
  List<NotificationEventRecord> pollEventsSync() {
    if (!_canUseChannel) return _fallback.pollEventsSync();
    return _eventBuffer.drainSync(_fetchEvents, _trackBackground);
  }

  /// Returns the push messages buffered by the previous call and fetches the next batch in the
  /// background.
  @override
  List<PushMessageRecord> pollPushMessagesSync() {
    if (!_canUseChannel) return _fallback.pollPushMessagesSync();
    return _pushBuffer.drainSync(_fetchPushMessages, _trackBackground);
  }
}

/// Invoked automatically by Flutter's generated plugin registrant before `main()`, so
/// `NotificationsClient()` (methods and event streams) works in any fresh Flutter app with zero
/// manual setup.
abstract final class NvNotificationsFlutterPlugin {
  static FlutterNotificationsAdapter? _adapter;
  static NotificationsLocalProvider? _provider;
  static NvLocalEventHub? _hub;

  static FlutterNotificationsAdapter _ensureAdapter() =>
      _adapter ??= FlutterNotificationsAdapter();

  static NvLocalEventHub _ensureHub() {
    final existing = _hub;
    if (existing != null) return existing;
    final adapter = _ensureAdapter();
    final hub = NvLocalEventHub();
    adapter.clicked.listen((ev) {
      hub.emit(
        NotificationsDirectConstants.serviceId,
        NotificationsDirectConstants.eventClicked,
        0,
        ev.encodeWire(),
      );
    });
    adapter.dismissed.listen((ev) {
      hub.emit(
        NotificationsDirectConstants.serviceId,
        NotificationsDirectConstants.eventDismissed,
        0,
        ev.encodeWire(),
      );
    });
    adapter.pushTokenChanged.listen((ev) {
      hub.emit(
        NotificationsDirectConstants.serviceId,
        NotificationsDirectConstants.eventPushTokenChanged,
        1,
        ev.encodeWire(),
      );
    });
    adapter.pushReceived.listen((ev) {
      hub.emit(
        NotificationsDirectConstants.serviceId,
        NotificationsDirectConstants.eventPushReceived,
        0,
        ev.encodeWire(),
      );
    });
    _hub = hub;
    return hub;
  }

  static void registerWith() {
    NvServiceRegistry.registerDefaultProviderFactory(
      NotificationsDirectConstants.serviceId,
      () => _provider ??= _ensureAdapter().toLocalProvider(),
    );
    NvServiceRegistry.registerDefaultEventTransportFactory(
      NotificationsDirectConstants.serviceId,
      _ensureHub,
    );
  }
}
