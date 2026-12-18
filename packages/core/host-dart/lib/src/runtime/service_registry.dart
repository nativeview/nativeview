/// Isolate-wide service registry (lazy default module loaders, provider/event factories, and
/// explicit overrides) plus in-process [NvLocalEventHub] for standalone module events.
library;

import 'dart:async';
import 'dart:typed_data';

import '../generated/nv_abi_const.generated.dart';
import 'direct_hybrid.dart';
import 'service_transport.dart';

/// In-process [NvServiceTransport] delivering push events (with retained snapshot replay) to
/// zero-arg clients when a module is used standalone without an attached Native View runtime.
final class NvLocalEventHub implements NvServiceTransport {
  final Map<int, Set<StreamController<NvRawHostEvent>>> _subs =
      <int, Set<StreamController<NvRawHostEvent>>>{};
  final Map<int, Map<int, NvRawHostEvent>> _retained = <int, Map<int, NvRawHostEvent>>{};

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    throw DirectException(ModStatus.unsupported.code, 'NvLocalEventHub only delivers events');
  }

  @override
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    NvCancelToken? cancelToken,
  }) {
    return Future<Uint8List>.error(
      DirectException(ModStatus.unsupported.code, 'NvLocalEventHub only delivers events'),
    );
  }

  /// Emits one raw event to all active subscribers for [serviceId], caching it if retained.
  void emit(int serviceId, int eventId, int flags, Uint8List payload) {
    final ev = NvRawHostEvent(
      serviceId: serviceId,
      eventId: eventId,
      flags: flags,
      payload: payload,
    );
    if ((flags & nvDirectEventFlagRetained) != 0) {
      (_retained[serviceId] ??= <int, NvRawHostEvent>{})[eventId] = ev;
    }
    final set = _subs[serviceId];
    if (set == null || set.isEmpty) return;
    for (final ctrl in List<StreamController<NvRawHostEvent>>.of(set)) {
      if (!ctrl.isClosed) ctrl.add(ev);
    }
  }

  @override
  Stream<NvRawHostEvent> events(int serviceId) {
    late final StreamController<NvRawHostEvent> ctrl;
    ctrl = StreamController<NvRawHostEvent>(
      onListen: () {
        (_subs[serviceId] ??= <StreamController<NvRawHostEvent>>{}).add(ctrl);
        final retained = _retained[serviceId];
        if (retained != null) {
          for (final ev in List<NvRawHostEvent>.of(retained.values)) {
            if (!ctrl.isClosed) ctrl.add(ev);
          }
        }
      },
      onCancel: () {
        final set = _subs[serviceId];
        set?.remove(ctrl);
        if (set != null && set.isEmpty) _subs.remove(serviceId);
      },
    );
    return ctrl.stream;
  }
}

/// Isolate-wide registry of in-process module providers, lazy default loaders/factories, per-service
/// event hubs, and the default [NvServiceTransport] used by zero-argument client constructors.
abstract final class NvServiceRegistry {
  static final Map<int, Object> _providers = <int, Object>{};
  static final Map<int, Object Function()> _defaultProviderFactories = <int, Object Function()>{};
  static final Map<int, Object> _defaultProviders = <int, Object>{};
  static final Map<int, void Function()> _defaultModuleLoaders = <int, void Function()>{};
  static final Set<int> _loadedModules = <int>{};
  static NvServiceTransport? _defaultTransport;
  static final Map<int, NvServiceTransport> _eventTransports = <int, NvServiceTransport>{};
  static final Map<int, NvServiceTransport Function()> _defaultEventFactories =
      <int, NvServiceTransport Function()>{};
  static final Map<int, NvServiceTransport> _defaultEventTransports = <int, NvServiceTransport>{};
  static bool _defaultsCleared = false;

  /// Registers a lazy one-time module loader invoked on first `<Name>Client()` construction.
  static void registerDefaultModuleLoader(int serviceId, void Function() loader) {
    _defaultModuleLoaders.putIfAbsent(serviceId, () => loader);
  }

  /// Invokes any registered default module loader for [serviceId] at most once.
  static void ensureModuleLoaded(int serviceId) {
    if (_defaultsCleared || _loadedModules.contains(serviceId)) return;
    final loader = _defaultModuleLoaders[serviceId];
    if (loader == null) return;
    _loadedModules.add(serviceId);
    loader();
  }

  /// Registers an explicit in-process provider override for [serviceId] (zero FFI hop).
  static void registerProvider(int serviceId, Object provider) {
    _providers[serviceId] = provider;
  }

  /// Removes any explicit in-process provider override for [serviceId] (leaving defaults intact).
  static void unregisterProvider(int serviceId) {
    _providers.remove(serviceId);
  }

  /// Registers a lazy default provider factory (invoked at most once on first lookup).
  static void registerDefaultProviderFactory(int serviceId, Object Function() factory) {
    _defaultProviderFactories.putIfAbsent(serviceId, () => factory);
  }

  /// Returns the registered in-process provider for [serviceId] if it matches [T].
  static T? provider<T>(int serviceId) {
    final explicit = _providers[serviceId];
    if (explicit != null) return explicit is T ? explicit as T : null;
    if (_defaultsCleared) return null;
    var resolved = _defaultProviders[serviceId];
    if (resolved == null) {
      final factory = _defaultProviderFactories[serviceId];
      if (factory != null) {
        resolved = factory();
        if (!_defaultsCleared) _defaultProviders[serviceId] = resolved;
      }
    }
    return resolved is T ? resolved : null;
  }

  /// Sets (or clears with `null`) the default [NvServiceTransport].
  static void setDefaultTransport(NvServiceTransport? transport) {
    _defaultTransport = transport;
  }

  /// Clears the default transport only if it is identical to [expected].
  static void clearDefaultTransportIf(NvServiceTransport expected) {
    if (identical(_defaultTransport, expected)) _defaultTransport = null;
  }

  /// Returns the registered default [NvServiceTransport], if any.
  static NvServiceTransport? get defaultTransport => _defaultTransport;

  /// Registers an explicit per-service event transport (used when no default transport is set).
  static void registerEventTransport(int serviceId, NvServiceTransport transport) {
    _eventTransports[serviceId] = transport;
  }

  /// Removes any explicit per-service event transport override for [serviceId].
  static void unregisterEventTransport(int serviceId) {
    _eventTransports.remove(serviceId);
  }

  /// Registers a lazy default per-service event transport factory.
  static void registerDefaultEventTransportFactory(
    int serviceId,
    NvServiceTransport Function() factory,
  ) {
    _defaultEventFactories.putIfAbsent(serviceId, () => factory);
  }

  /// Resolves the event transport for [serviceId]: [defaultTransport] → explicit override →
  /// lazy default event hub.
  static NvServiceTransport? eventTransport(int serviceId) {
    final tx = _defaultTransport;
    if (tx != null) return tx;
    final explicit = _eventTransports[serviceId];
    if (explicit != null) return explicit;
    if (_defaultsCleared) return null;
    var resolved = _defaultEventTransports[serviceId];
    if (resolved == null) {
      final factory = _defaultEventFactories[serviceId];
      if (factory != null) {
        resolved = factory();
        if (!_defaultsCleared) _defaultEventTransports[serviceId] = resolved;
      }
    }
    return resolved;
  }

  /// Clears active providers, transports, and suppresses default factories until [restoreDefaults].
  static void clear() {
    _providers.clear();
    _defaultProviders.clear();
    _loadedModules.clear();
    _defaultTransport = null;
    _eventTransports.clear();
    _defaultEventTransports.clear();
    _defaultsCleared = true;
  }

  /// Re-enables module-registered default loaders and factories after [clear].
  static void restoreDefaults() {
    _defaultsCleared = false;
  }

  /// `true` after [clear] until [restoreDefaults] is called.
  static bool get isDefaultsCleared => _defaultsCleared;
}
