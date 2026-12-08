import 'dart:convert';
import 'dart:ffi' as ffi;

import 'package:flutter/foundation.dart';
import 'package:nativeview_storage_dart/nativeview_storage_dart.dart';

/// Backend mode active inside [StorageShowcaseController].
enum StorageBackendMode {
  directFfiWal,
  inMemoryFallback,
}

/// Interactive controller driving either a live Rust WAL [StorageDirectClient] (via `dart:ffi`)
/// or an [InMemoryStorageStore] fallback for pure-Dart widget testing.
class StorageShowcaseController extends ChangeNotifier {
  StorageShowcaseController._({
    required this.mode,
    StorageDirectClient? directClient,
    InMemoryStorageStore? fallbackStore,
  })  : _directClient = directClient,
        _fallbackStore = fallbackStore;

  /// Opens a live [StorageDirectClient] when [dylibPath] is provided and resolvable, otherwise
  /// falls back cleanly to [InMemoryStorageStore].
  factory StorageShowcaseController.open({String? dylibPath}) {
    if (dylibPath != null && dylibPath.isNotEmpty) {
      final lib = ffi.DynamicLibrary.open(dylibPath);
      final client = StorageDirectClient.resolve(lib);
      return StorageShowcaseController._(
        mode: StorageBackendMode.directFfiWal,
        directClient: client,
      );
    }
    return StorageShowcaseController._(
      mode: StorageBackendMode.inMemoryFallback,
      fallbackStore: InMemoryStorageStore(),
    );
  }

  final StorageBackendMode mode;
  final StorageDirectClient? _directClient;
  final InMemoryStorageStore? _fallbackStore;

  String _namespace = 'prefs';
  String _lastValue = '(none)';
  String _lastStatus = 'Ready';
  int _batchRuns = 0;
  int _totalOps = 0;

  String get namespace => _namespace;
  String get lastValue => _lastValue;
  String get lastStatus => _lastStatus;
  int get batchRuns => _batchRuns;
  int get totalOps => _totalOps;

  static Uint8List _bytes(String s) => Uint8List.fromList(utf8.encode(s));

  void selectNamespace(String next) {
    if (next.isEmpty || next == _namespace) {
      return;
    }
    _namespace = next;
    _lastStatus = 'Switched namespace -> $next';
    notifyListeners();
  }

  void putEntry(String key, String value) {
    final keyBytes = _bytes(key);
    final valBytes = _bytes(value);
    if (_directClient != null) {
      _directClient.put(_namespace, keyBytes, valBytes);
    } else {
      _fallbackStore!.put(_namespace, keyBytes, valBytes);
    }
    _lastValue = value;
    _totalOps += 1;
    _lastStatus = 'PUT $_namespace/$key (${valBytes.length} B)';
    notifyListeners();
  }

  String? readEntry(String key) {
    final keyBytes = _bytes(key);
    final raw = _directClient != null
        ? _directClient.getValue(_namespace, keyBytes)
        : _fallbackStore!.getValue(_namespace, keyBytes);
    _totalOps += 1;
    if (raw == null) {
      _lastValue = '(missing)';
      _lastStatus = 'GET $_namespace/$key -> null';
      notifyListeners();
      return null;
    }
    final decoded = utf8.decode(raw);
    _lastValue = decoded;
    _lastStatus = 'GET $_namespace/$key -> "$decoded"';
    notifyListeners();
    return decoded;
  }

  bool deleteEntry(String key) {
    final keyBytes = _bytes(key);
    final existed = _directClient != null
        ? _directClient.delete(_namespace, keyBytes)
        : _fallbackStore!.delete(_namespace, keyBytes);
    _totalOps += 1;
    _lastValue = existed ? '(deleted)' : '(not found)';
    _lastStatus = 'DELETE $_namespace/$key -> $existed';
    notifyListeners();
    return existed;
  }

  /// Runs a coalesced 5-op [StorageBatch] (3 puts + read + delete) verifying atomic WAL batching.
  String runAtomicBatch() {
    final batch = StorageBatch();
    batch
      ..put(_namespace, _bytes('batch.a'), _bytes('alpha'))
      ..put(_namespace, _bytes('batch.b'), _bytes('beta'))
      ..put(_namespace, _bytes('batch.c'), _bytes('gamma'));
    final readB = batch.getValue(_namespace, _bytes('batch.b'));
    final delA = batch.delete(_namespace, _bytes('batch.a'));

    String summary;
    if (_directClient != null) {
      final replies = _directClient.submitBatch(batch);
      final bVal = utf8.decode(replies.read(readB)!);
      final aDeleted = replies.read(delA);
      summary = 'FFI batch(${batch.opCount} ops): batch.b=$bVal, deleted(batch.a)=$aDeleted';
    } else {
      _fallbackStore!.put(_namespace, _bytes('batch.a'), _bytes('alpha'));
      _fallbackStore.put(_namespace, _bytes('batch.b'), _bytes('beta'));
      _fallbackStore.put(_namespace, _bytes('batch.c'), _bytes('gamma'));
      final bVal = utf8.decode(_fallbackStore.getValue(_namespace, _bytes('batch.b'))!);
      final aDeleted = _fallbackStore.delete(_namespace, _bytes('batch.a'));
      summary = 'Memory batch(${batch.opCount} ops): batch.b=$bVal, deleted(batch.a)=$aDeleted';
    }
    _batchRuns += 1;
    _totalOps += batch.opCount;
    _lastValue = 'beta';
    _lastStatus = summary;
    notifyListeners();
    return summary;
  }

  @override
  void dispose() {
    _directClient?.dispose();
    super.dispose();
  }
}
