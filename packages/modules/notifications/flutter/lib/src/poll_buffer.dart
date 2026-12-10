/// Serialized, bounded drain buffer shared by the `pollEvents` and `pollPushMessages` channel calls.
library;

import 'dart:async';
import 'dart:collection';

import 'package:nativeview_notifications_dart/web.dart';

/// Delivers natively queued records exactly once, in FIFO order, to both synchronous and
/// asynchronous pollers.
///
/// Every native drain runs on one serialized chain, so an async poll never overtakes a background
/// fetch started by an earlier sync poll. Sync polls return what the previous background fetch
/// buffered (bounded by `maxNotificationPendingEvents`, oldest dropped first).
final class PollBuffer<T> {
  static const int _cap = NvNotificationsPolicy.maxNotificationPendingEvents;

  final Queue<T> _buffered = Queue<T>();
  Future<void> _chain = Future<void>.value();

  /// Number of records fetched by a background sync poll and not yet returned.
  int get bufferedCount => _buffered.length;

  Future<R> _serialized<R>(Future<R> Function() task) {
    final next = _chain.then<R>((_) => task());
    _chain = next.then<void>((_) {}, onError: (Object _, StackTrace __) {});
    return next;
  }

  List<T> _takeAll() {
    if (_buffered.isEmpty) return List<T>.empty();
    final out = List<T>.unmodifiable(_buffered);
    _buffered.clear();
    return out;
  }

  /// Fetches the next native batch after every earlier fetch and returns it behind any records
  /// still buffered by a sync poll.
  Future<List<T>> drainAsync(Future<List<T>> Function() fetch) => _serialized(() async {
        final remote = await fetch();
        if (_buffered.isEmpty) return remote;
        _buffered.addAll(remote);
        while (_buffered.length > _cap) {
          _buffered.removeFirst();
        }
        return _takeAll();
      });

  /// Returns the records buffered so far and schedules the next native fetch through [track].
  List<T> drainSync(Future<List<T>> Function() fetch, void Function(Future<void>) track) {
    final drained = _takeAll();
    track(_serialized(() async {
      for (final record in await fetch()) {
        if (_buffered.length >= _cap) _buffered.removeFirst();
        _buffered.addLast(record);
      }
    }));
    return drained;
  }
}
