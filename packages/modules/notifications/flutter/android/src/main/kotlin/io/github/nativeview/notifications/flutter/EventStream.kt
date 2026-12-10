package io.github.nativeview.notifications.flutter

import io.flutter.plugin.common.EventChannel
import io.github.nativeview.hybrid.PushRegistration
import io.github.nativeview.hybrid.PushTransportKind
import io.github.nativeview.notifications.AndroidNotificationsHost
import io.github.nativeview.notifications.NativeNotificationsHost
import io.github.nativeview.notifications.NotificationEvents
import io.github.nativeview.notifications.toHybridRecord

/**
 * Streams `clicked` / `dismissed` / `pushTokenChanged` / `pushReceived` to Dart over
 * `io.github.nativeview.notifications/events`. Each event is `[name, payload]`: the generated wire
 * encoding of the record, or the plain id string for `dismissed`. Subscribing replays the current
 * push registration (the retained `pushTokenChanged`).
 */
internal class EventStream(
    private val host: AndroidNotificationsHost,
    private val onMain: (() -> Unit) -> Unit,
) : EventChannel.StreamHandler, NotificationEvents.Listener {

    @Volatile
    private var sink: EventChannel.EventSink? = null

    /** Orders the listen-time replay against live rotations; guards [lastRegistration]. */
    private val registrationLock = Any()
    private var lastRegistration: PushRegistration? = null

    override fun onListen(arguments: Any?, events: EventChannel.EventSink) {
        synchronized(registrationLock) {
            sink = events
            lastRegistration = null
            host.setListener(this)
            // A rotation racing this replay either lands first (and is replayed here) or after
            // (and is emitted after); the same registration is never emitted twice in a row.
            host.currentPushRegistration(0L)?.let(::emitRegistrationLocked)
        }
    }

    override fun onCancel(arguments: Any?) {
        synchronized(registrationLock) {
            sink = null
            lastRegistration = null
        }
        host.setListener(null)
    }

    /** Stops delivery (engine detach); the host's listener is cleared by its `dispose`. */
    fun close() {
        sink = null
    }

    override fun onNotificationEvent(record: NotificationEvents.Record) {
        if (record.kind == NativeNotificationsHost.EVENT_DISMISSED) {
            emit(EVENT_DISMISSED, record.id)
        } else {
            emit(EVENT_CLICKED, encodeWire(record.toHybridRecord()::encodeWire))
        }
    }

    override fun onPushTokenChanged(transport: Int, token: String?) {
        if (token == null) return
        val registration = PushRegistration(transport = PushTransportKind.fromRaw(transport), token = token)
        synchronized(registrationLock) { emitRegistrationLocked(registration) }
    }

    override fun onPushReceived(message: NotificationEvents.PushMessage) {
        emit(EVENT_PUSH_RECEIVED, encodeWire(message.toHybridRecord()::encodeWire))
    }

    private fun emitRegistrationLocked(registration: PushRegistration) {
        if (registration == lastRegistration) return
        lastRegistration = registration
        emit(EVENT_PUSH_TOKEN_CHANGED, encodeWire(registration::encodeWire))
    }

    private fun emit(name: String, payload: Any) {
        onMain { sink?.success(listOf(name, payload)) }
    }

    companion object {
        const val CHANNEL_NAME = "io.github.nativeview.notifications/events"
        const val EVENT_CLICKED = "clicked"
        const val EVENT_DISMISSED = "dismissed"
        const val EVENT_PUSH_TOKEN_CHANGED = "pushTokenChanged"
        const val EVENT_PUSH_RECEIVED = "pushReceived"
    }
}
