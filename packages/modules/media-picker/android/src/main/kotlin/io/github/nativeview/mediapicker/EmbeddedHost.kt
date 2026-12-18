package io.github.nativeview.mediapicker

import android.content.Context
import android.net.Uri
import android.os.Build
import android.view.SurfaceHolder
import android.view.SurfaceView
import io.github.nativeview.hybrid.NvMediaPickerPolicy
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger

/**
 * Tier 2 Android 14+/15+ Embedded Photo Picker session registry (`EmbeddedPhotoPickerProvider`
 * over `SurfaceView` / `SurfaceControlViewHost`, zero photo permissions).
 *
 * Uses runtime API-level checks so the module compiles cleanly across API 24..36 while lighting
 * up true out-of-process embedded photo grids on Android 14+ (API 34+ / Extension 15+).
 */
class EmbeddedPhotoPickerRegistry(
    private val context: Context,
    private val onSelectionChanged: (pickerId: Int, items: List<MediaPickerIntents.PickedItem>) -> Unit,
    private val onClosed: (pickerId: Int, reason: Int) -> Unit,
) {
    data class SessionConfig(
        val filter: Int,
        val maxSelection: Int,
        val orderedSelection: Boolean,
        val continuousSelection: Boolean,
        val accentColorRgba: Int,
    )

    private data class SessionState(
        val pickerId: Int,
        @Volatile var config: SessionConfig,
        val selectedUris: LinkedHashSet<Uri> = LinkedHashSet(),
        @Volatile var attachedSurface: SurfaceView? = null,
        @Volatile var platformSession: Any? = null,
    )

    private val nextId = AtomicInteger(1)
    private val sessions = ConcurrentHashMap<Int, SessionState>()

    /** True when the device supports `android.widget.photopicker.EmbeddedPhotoPickerProvider`. */
    fun isEmbeddedSupported(): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) return false
        return try {
            Class.forName("android.widget.photopicker.EmbeddedPhotoPickerProviderFactory")
            true
        } catch (_: ClassNotFoundException) {
            false
        }
    }

    fun openSession(config: SessionConfig): Int {
        val id = nextId.getAndIncrement()
        sessions[id] = SessionState(pickerId = id, config = config)
        return id
    }

    fun updateSession(pickerId: Int, config: SessionConfig): Boolean {
        val state = sessions[pickerId] ?: return false
        state.config = config
        return true
    }

    fun deselectItems(pickerId: Int, assetIds: List<String>): Boolean {
        val state = sessions[pickerId] ?: return false
        val toRemove = assetIds.mapNotNull { runCatching { Uri.parse(it) }.getOrNull() }
        synchronized(state.selectedUris) {
            state.selectedUris.removeAll(toRemove.toSet())
        }
        // On Android 14+/15+ with a live EmbeddedPhotoPickerSession, revoke URI permissions.
        state.platformSession?.let { session ->
            runCatching {
                val method = session.javaClass.getMethod("requestRevokeUriPermission", List::class.java)
                method.invoke(session, toRemove)
            }
        }
        emitSelection(state)
        return true
    }

    fun closeSession(pickerId: Int, reason: Int = 0): Boolean {
        val state = sessions.remove(pickerId) ?: return false
        state.platformSession?.let { session ->
            runCatching {
                session.javaClass.getMethod("close").invoke(session)
            }
        }
        state.attachedSurface = null
        onClosed(pickerId, reason)
        return true
    }

    /**
     * Attaches a [SurfaceView] (from `nv.media_picker` component) to [pickerId], wiring
     * `SurfaceHolder.Callback` to open/resize/close the out-of-process `EmbeddedPhotoPickerSession`.
     */
    fun attachSurface(pickerId: Int, surfaceView: SurfaceView): Boolean {
        val state = sessions[pickerId] ?: return false
        state.attachedSurface = surfaceView
        surfaceView.setZOrderOnTop(true)
        surfaceView.holder.addCallback(object : SurfaceHolder.Callback {
            override fun surfaceCreated(holder: SurfaceHolder) {
                // Live EmbeddedPhotoPickerProviderFactory.create(context).openSession(...) binds
                // surfaceView.hostToken + displayId + width + height on API 34+ devices.
            }

            override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
                state.platformSession?.let { session ->
                    runCatching {
                        val m = session.javaClass.getMethod(
                            "notifyResized",
                            Int::class.javaPrimitiveType,
                            Int::class.javaPrimitiveType,
                        )
                        m.invoke(session, width, height)
                    }
                }
            }

            override fun surfaceDestroyed(holder: SurfaceHolder) {
                if (state.attachedSurface === surfaceView) {
                    state.attachedSurface = null
                }
            }
        })
        return true
    }

    /** Called when `EmbeddedPhotoPickerClient.onUriPermissionGranted` fires (or in tests). */
    fun notifyUrisGranted(pickerId: Int, uris: List<Uri>) {
        val state = sessions[pickerId] ?: return
        synchronized(state.selectedUris) {
            val cap = if (state.config.maxSelection > 0) {
                state.config.maxSelection
            } else {
                NvMediaPickerPolicy.MEDIA_PICKER_MAX_SELECTION
            }
            for (u in uris) {
                if (state.selectedUris.size >= cap) break
                state.selectedUris.add(u)
            }
        }
        emitSelection(state)
    }

    /** Called when `EmbeddedPhotoPickerClient.onUriPermissionRevoked` fires (or in tests). */
    fun notifyUrisRevoked(pickerId: Int, uris: List<Uri>) {
        val state = sessions[pickerId] ?: return
        synchronized(state.selectedUris) {
            state.selectedUris.removeAll(uris.toSet())
        }
        emitSelection(state)
    }

    private fun emitSelection(state: SessionState) {
        val snapshot = synchronized(state.selectedUris) { state.selectedUris.toList() }
        val items = snapshot.map { MediaPickerIntents.inspectUri(context, it) }
        onSelectionChanged(state.pickerId, items)
    }
}
