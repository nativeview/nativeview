/// Web-safe (zero `dart:ffi`) Storage namespace/key validation and test/fallback store.
library;

import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';

/// Validates non-empty namespace and key inputs before writing to storage.
///
/// [key] may be a `String` (encoded as UTF-8), `Uint8List`, or `List<int>`.
void validateStorageKey(String namespace, Object key) {
  if (namespace.isEmpty || namespace.contains('\u0000')) {
    throw DirectException(
      ModStatus.invalidArg.code,
      'storage namespace must be non-empty and contain no NUL characters',
    );
  }
  if (key is String ? key.isEmpty : nvRawBytes(key).isEmpty) {
    throw DirectException(
      ModStatus.invalidArg.code,
      'storage key must be non-empty',
    );
  }
}

/// Pure-Dart binary key-value store interface mirroring `HybridStorageSpec`.
abstract interface class StorageStore {
  /// Returns an unmodifiable zero-copy view (or owned bytes) of the stored value for
  /// `(namespace, key)`, or `null` if absent.
  ///
  /// [key] accepts `String` (encoded as UTF-8), `Uint8List`, or `List<int>`.
  Uint8List? getValue(String namespace, Object key);

  /// Inserts or replaces `(namespace, key) -> value`.
  ///
  /// [key] and [value] accept `String` (encoded as UTF-8), `Uint8List`, or `List<int>`.
  void put(String namespace, Object key, Object value);

  /// Removes `(namespace, key)`, returning `true` if an entry existed.
  ///
  /// [key] accepts `String` (encoded as UTF-8), `Uint8List`, or `List<int>`.
  bool delete(String namespace, Object key);
}

/// In-memory binary [StorageStore] for pure-Dart tests and non-FFI previews.
///
/// Isolates mutable inputs once on [put] (zero-copy when already an unmodifiable view) and
/// returns an unmodifiable view on [getValue] so reads allocate and copy nothing.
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
  Uint8List? getValue(String namespace, Object key) {
    final keyBytes = nvWireBytes(key);
    validateStorageKey(namespace, keyBytes);
    return _namespaces[namespace]?[_encodeKey(keyBytes)];
  }

  @override
  void put(String namespace, Object key, Object value) {
    final keyBytes = nvWireBytes(key);
    final valBytes = nvWireBytes(value);
    validateStorageKey(namespace, keyBytes);
    final bucket = _namespaces.putIfAbsent(namespace, () => <String, Uint8List>{});
    // Only the caller's own mutable list needs a copy; a string or other list was just converted.
    final owned = !identical(valBytes, value) || identical(valBytes.asUnmodifiableView(), valBytes);
    bucket[_encodeKey(keyBytes)] = (owned ? valBytes : Uint8List.fromList(valBytes)).asUnmodifiableView();
  }

  @override
  bool delete(String namespace, Object key) {
    final keyBytes = nvWireBytes(key);
    validateStorageKey(namespace, keyBytes);
    final bucket = _namespaces[namespace];
    if (bucket == null) {
      return false;
    }
    final removed = bucket.remove(_encodeKey(keyBytes)) != null;
    if (bucket.isEmpty) {
      _namespaces.remove(namespace);
    }
    return removed;
  }
}
