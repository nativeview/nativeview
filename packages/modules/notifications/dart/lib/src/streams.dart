/// Shared live-event stream helpers for notifications adapters (web-safe).
library;

import 'builders.dart';
import 'notifications_hybrid_types.generated.dart';

/// Broadcast `pushTokenChanged` stream over [live] that first replays [current]'s registration to
/// each new listener and never delivers the same registration twice in a row to one listener.
Stream<NotificationsPushTokenChangedEvent> retainedPushTokenStream(
  PushRegistration? Function() current,
  Stream<NotificationsPushTokenChangedEvent> live,
) =>
    Stream<NotificationsPushTokenChangedEvent>.multi((listener) {
      PushRegistration? last;
      void deliver(NotificationsPushTokenChangedEvent event) {
        final previous = last;
        if (previous != null && samePushRegistration(previous, event.registration)) return;
        last = event.registration;
        listener.add(event);
      }

      final retained = current();
      if (retained != null) deliver(NotificationsPushTokenChangedEvent(registration: retained));
      final sub = live.listen(deliver, onError: listener.addError, onDone: listener.close);
      listener
        ..onCancel = sub.cancel
        ..onPause = sub.pause
        ..onResume = sub.resume;
    }, isBroadcast: true);
