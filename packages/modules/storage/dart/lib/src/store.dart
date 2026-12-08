/// Web-safe (zero `dart:ffi`) Storage namespace/key validation and test/fallback store.
library;

import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';

/// Validates non-empty namespace and key inputs before writing to storage.
void validateStorageKey(String namespace, Uint8List key) {
  if (namespace.isEmpty || namespace.contains('\u0000')) {
    throw DirectException(
      ModStatus.invalidArg.code,
      'storage namespace must be non-empty and contain no NUL characters',
    );
  }
  if (key.isEmpty) {
    throw DirectException(
      ModStatus.invalidArg.code,
      'storage key must be non-empty',
    );
  }
}

/// Pure-Dart binary key-value store interface mirroring `HybridStorageSpec`.
abstract interface class StorageStore {
  /// Returns a defensive copy of the stored value for `(namespace, key)`, or `null` if absent.
  Uint8List? getValue(String namespace, Uint8List key);

  /// Inserts or replaces `(namespace, key) -> value`.
  void put(String namespace, Uint8List key, Uint8List value);

  /// Removes `(namespace, key)`, returning `true` if an entry existed.
  bool delete(String namespace, Uint8List key);
}

/// In-memory binary [StorageStore] for pure-Dart tests and non-FFI previews.
///
/// Copies keys and values defensively on every call so caller mutations cannot alias stored bytes.
final class InMemoryStorageStore implements StorageStore {
  final Map<String, Map<String, Uint8List>> _namespaces = <String, Map<String, Uint8List>>{};

  /// Total entries across all namespaces.
  int get entryCount {
    var total = 0;
    for (final bucket in _namespaces.values) {
      total += bucket.length;
    }
    return total;
  }

  /// Sorted list of active namespaces with at least one entry.
  List<String> get namespaces {
    final names = _namespaces.entries
        .where((e) => e.value.isNotEmpty)
        .map((e) => e.key)
        .toList()
      ..sort();
    return names;
  }

  String _encodeKey(Uint8List key) {
    final sb = StringBuffer();
    for (final b in key) {
      sb.write(b.toRadixString(16).padLeft(2, '0'));
    }
    return sb.toString();
  }

  @override
  Uint8List? getValue(String namespace, Uint8List key) {
    validateStorageKey(namespace, key);
    final stored = _namespaces[namespace]?[_encodeKey(key)];
    return stored == null ? null : Uint8List.fromList(stored);
  }

  @override
  void put(String namespace, Uint8List key, Uint8List value) {
    validateStorageKey(namespace, key);
    final bucket = _namespaces.putIfAbsent(namespace, () => <String, Uint8List>{});
    bucket[_encodeKey(key)] = Uint8List.fromList(value);
  }

  @override
  bool delete(String namespace, Uint8List key) {
    validateStorageKey(namespace, key);
    final bucket = _namespaces[namespace];
    if (bucket == null) {
      return false;
    }
    final removed = bucket.remove(_encodeKey(key)) != null;
    if (bucket.isEmpty) {
      _namespaces.remove(namespace);
    }
    return removed;
  }
}
