package com.facebook.react.uimanager

import android.content.Context
import android.content.ContextWrapper
import android.view.View
import com.facebook.react.bridge.ReadableArray
import com.facebook.react.uimanager.events.Event
import com.facebook.react.uimanager.events.EventDispatcher

data class RecordedRnEvent(
    val surfaceId: Int,
    val targetTag: Int,
    val eventName: String,
    val payload: Map<String, Any?>,
)

class ThemedReactContext(base: Context) : ContextWrapper(base) {
    val recordedEvents = ArrayList<RecordedRnEvent>()

    internal val eventDispatcher = object : EventDispatcher {
        override fun dispatchEvent(event: Event<*>) {
            recordedEvents.add(
                RecordedRnEvent(
                    surfaceId = event.surfaceId,
                    targetTag = event.viewTag,
                    eventName = event.getEventName(),
                    payload = event.getEventData()?.toHashMap() ?: emptyMap(),
                ),
            )
        }
    }
}

object UIManagerHelper {
    fun getEventDispatcher(reactContext: ThemedReactContext): EventDispatcher? =
        reactContext.eventDispatcher

    @Suppress("UNUSED_PARAMETER")
    fun getEventDispatcherForReactTag(reactContext: ThemedReactContext, reactTag: Int): EventDispatcher? =
        reactContext.eventDispatcher

    @Suppress("UNUSED_PARAMETER")
    fun getSurfaceId(reactContext: ThemedReactContext): Int = 1
}

abstract class ViewManager<T : View, C> {
    abstract fun getName(): String
}

abstract class SimpleViewManager<T : View> : ViewManager<T, Any>() {
    abstract fun createViewInstance(reactContext: ThemedReactContext): T
    open fun onAfterUpdateTransaction(view: T) {}
    open fun onDropViewInstance(view: T) {}
    open fun receiveCommand(root: T, commandId: String, args: ReadableArray?) {}
    open fun getExportedCustomDirectEventTypeConstants(): MutableMap<String, Any>? = null
    open fun getExportedCustomBubblingEventTypeConstants(): MutableMap<String, Any>? = null
}
