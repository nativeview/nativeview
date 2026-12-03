package com.facebook.react.uimanager.events

import com.facebook.react.bridge.WritableMap

abstract class Event<T : Event<T>>(
    val surfaceId: Int,
    val viewTag: Int,
) {
    abstract fun getEventName(): String
    open fun getEventData(): WritableMap? = null
}

interface EventDispatcher {
    fun dispatchEvent(event: Event<*>)
}
