package io.github.nativeview.webauth.flutter

import android.app.Activity
import android.app.Application
import android.content.Intent
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import io.flutter.embedding.engine.plugins.FlutterPlugin
import io.flutter.embedding.engine.plugins.activity.ActivityAware
import io.flutter.embedding.engine.plugins.activity.ActivityPluginBinding
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import io.flutter.plugin.common.PluginRegistry
import io.github.nativeview.webauth.NativeWebAuthHost

/**
 * Android Flutter plugin bridging `io.github.nativeview.webauth/host` to [NativeWebAuthHost].
 */
class WebAuthFlutterPlugin :
    FlutterPlugin,
    MethodChannel.MethodCallHandler,
    ActivityAware,
    PluginRegistry.NewIntentListener {

    private val mainHandler = Handler(Looper.getMainLooper())
    private var channel: MethodChannel? = null
    private var host: NativeWebAuthHost? = null
    private var activity: Activity? = null
    private var activityBinding: ActivityPluginBinding? = null
    private var lifecycleApplication: Application? = null
    private var lifecycleCallbacks: Application.ActivityLifecycleCallbacks? = null

    override fun onAttachedToEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        host = NativeWebAuthHost(binding.applicationContext)
        channel = MethodChannel(binding.binaryMessenger, CHANNEL_NAME).also {
            it.setMethodCallHandler(this)
        }
    }

    override fun onDetachedFromEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        unregisterActivityLifecycle()
        channel?.setMethodCallHandler(null)
        channel = null
        host?.dispose()
        host = null
    }

    override fun onAttachedToActivity(binding: ActivityPluginBinding) {
        unregisterActivityLifecycle()
        val act = binding.activity
        activity = act
        activityBinding = binding
        binding.addOnNewIntentListener(this)

        val app = act.application
        val cb = object : Application.ActivityLifecycleCallbacks {
            override fun onActivityCreated(a: Activity, savedInstanceState: Bundle?) {}
            override fun onActivityStarted(a: Activity) {}
            override fun onActivityResumed(a: Activity) {
                if (a === activity) {
                    host?.onHostResume()
                }
            }
            override fun onActivityPaused(a: Activity) {
                if (a === activity) {
                    host?.onHostPause()
                }
            }
            override fun onActivityStopped(a: Activity) {}
            override fun onActivitySaveInstanceState(a: Activity, outState: Bundle) {}
            override fun onActivityDestroyed(a: Activity) {}
        }
        app.registerActivityLifecycleCallbacks(cb)
        lifecycleApplication = app
        lifecycleCallbacks = cb
    }

    private fun unregisterActivityLifecycle() {
        val app = lifecycleApplication
        val cb = lifecycleCallbacks
        if (app != null && cb != null) {
            app.unregisterActivityLifecycleCallbacks(cb)
        }
        lifecycleApplication = null
        lifecycleCallbacks = null
    }

    override fun onDetachedFromActivityForConfigChanges() {
        unregisterActivityLifecycle()
        activityBinding?.removeOnNewIntentListener(this)
        activityBinding = null
        activity = null
    }

    override fun onReattachedToActivityForConfigChanges(binding: ActivityPluginBinding) {
        onAttachedToActivity(binding)
    }

    override fun onDetachedFromActivity() {
        unregisterActivityLifecycle()
        activityBinding?.removeOnNewIntentListener(this)
        activityBinding = null
        activity = null
    }

    override fun onNewIntent(intent: Intent): Boolean {
        return host?.deliverCallbackUri(intent.data) == true
    }

    override fun onMethodCall(call: MethodCall, result: MethodChannel.Result) {
        val currentHost = host
        if (currentHost == null) {
            result.error("NV_-10", "WebAuth plugin detached", null)
            return
        }
        when (call.method) {
            "canAuthenticate" -> result.success(currentHost.canAuthenticate())
            "cancelSession" -> {
                val rc = currentHost.cancelSession()
                if (rc == NativeWebAuthHost.STATUS_OK) {
                    result.success(null)
                } else {
                    result.error("NV_$rc", "cancelSession failed", null)
                }
            }
            "authenticate" -> {
                val rawUrl = call.argument<Any>("url")
                val rawScheme = call.argument<Any>("callbackScheme")
                val rawEphemeral = call.argument<Any>("ephemeralSession")
                if (rawUrl !is String ||
                    rawScheme !is String ||
                    (rawEphemeral != null && rawEphemeral !is Boolean)
                ) {
                    result.error("NV_-4", "invalid web_auth arguments", null)
                    return
                }
                val ephemeral = (rawEphemeral as? Boolean) ?: false
                val rc = currentHost.authenticate(activity, rawUrl, rawScheme, ephemeral) { st, outcome, cb ->
                    mainHandler.post {
                        if (st == NativeWebAuthHost.STATUS_OK) {
                            result.success(mapOf("outcome" to outcome, "callbackUrl" to cb))
                        } else {
                            result.error("NV_$st", "authenticate failed", null)
                        }
                    }
                }
                if (rc != NativeWebAuthHost.STATUS_OK) {
                    result.error("NV_$rc", "authenticate rejected", null)
                }
            }
            else -> result.notImplemented()
        }
    }

    companion object {
        const val CHANNEL_NAME = "io.github.nativeview.webauth/host"
    }
}
