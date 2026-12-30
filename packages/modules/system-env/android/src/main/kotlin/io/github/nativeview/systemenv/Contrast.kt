package io.github.nativeview.systemenv

import android.app.UiModeManager
import android.content.Context
import android.database.ContentObserver
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.view.accessibility.AccessibilityManager
import io.github.nativeview.host.AndroidContrast

/** Android service access for the standalone system-env leaf, which has no rendering backend. */
internal class Contrast(private val context: Context) : AndroidContrast() {
    override fun highContrastText(): Boolean {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.BAKLAVA) {
            context.getSystemService(AccessibilityManager::class.java)?.let { return it.isHighContrastTextEnabled }
        }
        return Settings.Secure.getInt(context.contentResolver, HIGH_TEXT_CONTRAST, 0) != 0
    }

    override fun colorContrast(): Float =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            context.getSystemService(UiModeManager::class.java)?.contrast ?: 0f
        } else 0f

    override fun observeText(changed: Runnable): Runnable {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.BAKLAVA) {
            context.getSystemService(AccessibilityManager::class.java)?.let { return Api36.observe(context, it, changed) }
        }
        val resolver = context.contentResolver
        val observer = object : ContentObserver(Handler(Looper.getMainLooper())) {
            override fun onChange(selfChange: Boolean) = changed.run()
        }
        resolver.registerContentObserver(Settings.Secure.getUriFor(HIGH_TEXT_CONTRAST), false, observer)
        return Runnable { resolver.unregisterContentObserver(observer) }
    }

    override fun observeColor(changed: Runnable): Runnable? {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) return null
        val manager = context.getSystemService(UiModeManager::class.java) ?: return null
        return Api34.observe(context, manager, changed)
    }

    private object Api34 {
        fun observe(context: Context, manager: UiModeManager, changed: Runnable): Runnable {
            val listener = UiModeManager.ContrastChangeListener { changed.run() }
            manager.addContrastChangeListener(context.mainExecutor, listener)
            return Runnable { manager.removeContrastChangeListener(listener) }
        }
    }

    private object Api36 {
        fun observe(context: Context, manager: AccessibilityManager, changed: Runnable): Runnable {
            val listener = AccessibilityManager.HighContrastTextStateChangeListener { changed.run() }
            manager.addHighContrastTextStateChangeListener(context.mainExecutor, listener)
            return Runnable { manager.removeHighContrastTextStateChangeListener(listener) }
        }
    }
}
