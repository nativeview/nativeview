package io.github.nativeview.share.flutter

import android.app.Activity
import android.content.Intent
import io.flutter.embedding.engine.plugins.FlutterPlugin
import io.flutter.embedding.engine.plugins.activity.ActivityAware
import io.flutter.embedding.engine.plugins.activity.ActivityPluginBinding
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import io.flutter.plugin.common.PluginRegistry
import io.github.nativeview.hybrid.SharePayload
import io.github.nativeview.share.AndroidShareHost

/**
 * Flutter Android plugin exposing `io.github.nativeview.share/host` over [AndroidShareHost].
 */
class ShareFlutterPlugin :
    FlutterPlugin,
    MethodChannel.MethodCallHandler,
    ActivityAware,
    PluginRegistry.ActivityResultListener {

    private var channel: MethodChannel? = null
    private var host: AndroidShareHost? = null
    private var activityBinding: ActivityPluginBinding? = null
    private var nextRequestId: Long = 1L

    override fun onAttachedToEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        host = AndroidShareHost(binding.applicationContext)
        channel = MethodChannel(binding.binaryMessenger, CHANNEL_NAME).also {
            it.setMethodCallHandler(this)
        }
    }

    override fun onDetachedFromEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        channel?.setMethodCallHandler(null)
        channel = null
        host?.dispose()
        host = null
    }

    override fun onAttachedToActivity(binding: ActivityPluginBinding) {
        activityBinding = binding
        binding.addActivityResultListener(this)
        host?.attachActivity(binding.activity)
    }

    override fun onDetachedFromActivityForConfigChanges() {
        activityBinding?.removeActivityResultListener(this)
        activityBinding = null
        host?.attachActivity(null)
    }

    override fun onReattachedToActivityForConfigChanges(binding: ActivityPluginBinding) {
        onAttachedToActivity(binding)
    }

    override fun onDetachedFromActivity() {
        activityBinding?.removeActivityResultListener(this)
        activityBinding = null
        host?.attachActivity(null)
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?): Boolean {
        return host?.onActivityResult(requestCode, resultCode, data) ?: false
    }

    override fun onMethodCall(call: MethodCall, result: MethodChannel.Result) {
        val currentHost = host
        if (currentHost == null) {
            result.error("NV_-10", "Share plugin detached", null)
            return
        }
        when (call.method) {
            "canShare" -> result.success(currentHost.canShare(0L))
            "share" -> {
                val title = call.argument<String>("title")
                val text = call.argument<String>("text")
                val url = call.argument<String>("url")
                val subject = call.argument<String>("subject")
                val files = call.argument<List<String>>("filePaths") ?: emptyList()
                val reqId = nextRequestId++
                currentHost.share(
                    surfaceToken = 0L,
                    requestId = reqId,
                    payload = SharePayload(
                        title = title,
                        text = text,
                        url = url,
                        filePaths = files,
                        subject = subject,
                    ),
                ) { status, res ->
                    if (status == 0 && res != null) {
                        result.success(
                            mapOf(
                                "outcome" to res.outcome.rawValue,
                                "activityType" to res.activityType,
                            ),
                        )
                    } else {
                        result.error("NV_$status", "Android share failed", null)
                    }
                }
            }
            else -> result.notImplemented()
        }
    }

    companion object {
        const val CHANNEL_NAME = "io.github.nativeview.share/host"
    }
}
