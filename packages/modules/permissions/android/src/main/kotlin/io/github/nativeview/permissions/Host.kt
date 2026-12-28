package io.github.nativeview.permissions

import io.github.nativeview.hybrid.*
import android.Manifest.permission.*
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build.VERSION.SDK_INT
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import io.github.nativeview.host.WireCodec.ModStatus

private typealias Answer = (Int, PermissionState?) -> Unit

/** Construct in onCreate, before the activity reaches STARTED. */
class AndroidPermissionsHost(
    private val activity: ComponentActivity,
    private val changed: (Permission, PermissionState) -> Unit = { _, _ -> },
) : PermissionsProvider, DefaultLifecycleObserver {
    private val asked = activity.getSharedPreferences("nv.permissions", 0)
    private val states = mutableMapOf<Permission, PermissionState>()
    private val pending = linkedMapOf<Permission, MutableMap<Long, Answer>>()
    private var active: Permission? = null
    private var closed = false
    private val single = activity.registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        // RequestPermission collapses a cancelled dialog and a denial to false. Only
        // infer a final refusal after the OS previously offered a rationale.
        val key = active
        finish(granted || (key != null && (states[key] == PermissionState.Denied ||
            names(key).any(activity::shouldShowRequestPermissionRationale))))
    }
    private val multiple = activity.registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        finish(it.isNotEmpty())
    }

    init { activity.lifecycle.addObserver(this) }

    private fun names(p: Permission): Array<String> = when (p) {
        Permission.Camera -> arrayOf(CAMERA)
        Permission.Microphone -> arrayOf(RECORD_AUDIO)
        Permission.Location -> arrayOf(ACCESS_COARSE_LOCATION, ACCESS_FINE_LOCATION)
        Permission.Notifications -> if (SDK_INT >= 33) arrayOf(POST_NOTIFICATIONS) else emptyArray()
        Permission.Photos -> when {
            SDK_INT >= 34 -> arrayOf(READ_MEDIA_IMAGES, READ_MEDIA_VIDEO, READ_MEDIA_VISUAL_USER_SELECTED)
            SDK_INT >= 33 -> arrayOf(READ_MEDIA_IMAGES, READ_MEDIA_VIDEO)
            else -> arrayOf(READ_EXTERNAL_STORAGE)
        }
        Permission.LocalNetwork -> arrayOf(ACCESS_WIFI_STATE)
        Permission.LocationAlways -> if (SDK_INT >= 29) arrayOf(ACCESS_BACKGROUND_LOCATION) else arrayOf(ACCESS_FINE_LOCATION)
        Permission.PhotosAdd -> if (SDK_INT <= 28) arrayOf(WRITE_EXTERNAL_STORAGE) else emptyArray()
        Permission.Calendars -> arrayOf(READ_CALENDAR, WRITE_CALENDAR)
        Permission.Motion -> if (SDK_INT >= 29) arrayOf(ACTIVITY_RECOGNITION) else emptyArray()
        Permission.Contacts -> arrayOf(READ_CONTACTS)
        Permission.Bluetooth -> if (SDK_INT >= 31) arrayOf(BLUETOOTH_CONNECT, BLUETOOTH_SCAN) else arrayOf(BLUETOOTH)
    }

    private fun granted(name: String) = ContextCompat.checkSelfPermission(activity, name) == PackageManager.PERMISSION_GRANTED

    private fun read(p: Permission): PermissionState {
        val permissions = names(p)
        val state = when {
            p == Permission.Notifications && permissions.all(::granted) ->
                if (NotificationManagerCompat.from(activity).areNotificationsEnabled()) PermissionState.Granted
                else PermissionState.PermanentlyDenied
            p == Permission.Photos && SDK_INT >= 33 && granted(READ_MEDIA_IMAGES) && granted(READ_MEDIA_VIDEO) ->
                PermissionState.Granted
            permissions.all(::granted) -> PermissionState.Granted
            p == Permission.LocalNetwork -> PermissionState.Restricted
            p == Permission.LocationAlways && SDK_INT >= 30 && !granted(ACCESS_COARSE_LOCATION) ->
                PermissionState.NotDetermined
            permissions.any(::granted) -> PermissionState.Limited
            permissions.any { activity.packageManager.isPermissionRevokedByPolicy(it, activity.packageName) } ->
                PermissionState.Restricted
            permissions.any(activity::shouldShowRequestPermissionRationale) -> PermissionState.Denied
            asked.getBoolean(p.name, false) -> PermissionState.PermanentlyDenied
            else -> PermissionState.NotDetermined
        }
        if (state == PermissionState.Granted && asked.contains(p.name)) asked.edit().remove(p.name).apply()
        val previous = states.put(p, state)
        if (previous != null && previous != state) changed(p, state)
        return state
    }

    override fun onResume(owner: LifecycleOwner) {
        states.keys.toList().forEach { if (it != active) read(it) }
    }

    override fun onDestroy(owner: LifecycleOwner) {
        activity.lifecycle.removeObserver(this)
        closed = true
        active = null
        val callbacks = pending.values.flatMap { it.values }
        pending.clear()
        callbacks.forEach { it(ModStatus.CANCELLED.code, null) }
    }

    override fun check(surfaceToken: Long, requestId: Long, permission: Permission, onDone: Answer) {
        activity.runOnUiThread { onDone(ModStatus.OK.code, read(permission)) }
    }

    override fun request(surfaceToken: Long, requestId: Long, permission: Permission, onDone: Answer) {
        activity.runOnUiThread {
            if (closed) onDone(ModStatus.CANCELLED.code, null)
            else {
                pending.getOrPut(permission) { linkedMapOf() }[requestId] = onDone
                launchNext()
            }
        }
    }

    private fun launchNext() {
        if (closed || active != null) return
        val key = pending.keys.firstOrNull() ?: return
        active = key
        val state = read(key)
        if (key == Permission.LocationAlways && SDK_INT >= 30 && !granted(ACCESS_COARSE_LOCATION)) {
            finish(false)
            return
        }
        if (state != PermissionState.NotDetermined && state != PermissionState.Denied &&
            !(state == PermissionState.Limited && key == Permission.Photos)) {
            finish(false)
            return
        }
        val permissions = names(key)
        try {
            if (permissions.size == 1) single.launch(permissions.first()) else multiple.launch(permissions)
        } catch (_: RuntimeException) {
            finish(false, ModStatus.IO_ERROR)
        }
    }

    private fun finish(answered: Boolean, status: ModStatus = ModStatus.OK) {
        val key = active ?: return
        if (answered) asked.edit().putBoolean(key.name, true).apply()
        val state = read(key)
        val callbacks = pending.remove(key)
        active = null
        callbacks?.values?.forEach { it(status.code, if (status == ModStatus.OK) state else null) }
        launchNext()
    }

    override fun openAppSettings(surfaceToken: Long, requestId: Long, onDone: (Int, Boolean?) -> Unit) {
        activity.runOnUiThread {
            val intent = Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", activity.packageName, null))
            onDone(ModStatus.OK.code, runCatching { activity.startActivity(intent) }.isSuccess)
        }
    }

    override fun cancel(surfaceToken: Long, requestId: Long) {
        activity.runOnUiThread {
            val iterator = pending.iterator()
            for ((key, callbacks) in iterator) {
                callbacks.remove(requestId)
                if (callbacks.isEmpty() && key != active) iterator.remove()
            }
        }
    }
}
