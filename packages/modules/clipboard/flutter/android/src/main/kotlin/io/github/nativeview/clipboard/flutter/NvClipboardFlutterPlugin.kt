package io.github.nativeview.clipboard.flutter

import android.content.Context
import android.net.Uri
import io.flutter.embedding.engine.plugins.FlutterPlugin
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import io.github.nativeview.clipboard.AndroidClipboardHost
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.ClipboardFormat
import io.github.nativeview.hybrid.RichClipboardPayload
import java.io.File

/**
 * Native Android Flutter plugin bridging `io.github.nativeview.clipboard/flutter` directly onto
 * [AndroidClipboardHost] (`ClipboardManager`) for UTF-8 plain text, HTML, RTF, PNG images,
 * file lists, format presence checks, and clearing.
 */
class NvClipboardFlutterPlugin(
    private val fileUriProvider: ((File) -> Uri)? = null,
) : FlutterPlugin, MethodChannel.MethodCallHandler {
    constructor() : this(fileUriProvider = null)

    private var channel: MethodChannel? = null
    private var appContext: Context? = null
    private var host: AndroidClipboardHost? = null
    private var cachedDefaultProvider: ((Context, File) -> Uri)? = null
    private var detached: Boolean = true

    private fun activeHost(): AndroidClipboardHost? {
        if (detached) return null
        val ctx = appContext ?: return null
        val currentDefault = defaultFileUriProvider
        val existing = host
        if (existing != null && (fileUriProvider != null || currentDefault === cachedDefaultProvider)) {
            return existing
        }
        val resolvedProvider: ((File) -> Uri)? = fileUriProvider ?: currentDefault?.let { factory ->
            { file -> factory(ctx, file) }
        }
        cachedDefaultProvider = currentDefault
        return AndroidClipboardHost(ctx, fileUriProvider = resolvedProvider).also { host = it }
    }

    override fun onAttachedToEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        appContext = binding.applicationContext
        host = null
        cachedDefaultProvider = null
        detached = false
        channel = MethodChannel(binding.binaryMessenger, CHANNEL_NAME).also {
            it.setMethodCallHandler(this)
        }
    }

    override fun onDetachedFromEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        detached = true
        channel?.setMethodCallHandler(null)
        channel = null
        host = null
        appContext = null
        cachedDefaultProvider = null
    }

    override fun onMethodCall(call: MethodCall, result: MethodChannel.Result) {
        val activeHost = activeHost()
        if (activeHost == null) {
            result.error(
                "NV_${WireCodec.ModStatus.NULL_HANDLE.code}",
                "Clipboard plugin detached",
                null,
            )
            return
        }

        try {
            when (call.method) {
                "readText" -> result.success(activeHost.readText(0L))
                "writeText" -> {
                    val text = call.argument<Any?>("text") as? String
                        ?: throw WireCodec.DirectException(
                            WireCodec.ModStatus.INVALID_ARG.code,
                            "writeText requires string argument 'text'",
                        )
                    activeHost.writeText(0L, text)
                    result.success(null)
                }
                "hasText" -> result.success(activeHost.hasText(0L))
                "clear" -> {
                    activeHost.clear(0L)
                    result.success(null)
                }
                "readRich" -> {
                    val payload = activeHost.readRich(0L)
                    if (payload == null) {
                        result.success(null)
                    } else {
                        val map = HashMap<String, Any?>(3)
                        if (payload.plainText != null) map["plainText"] = payload.plainText
                        if (payload.html != null) map["html"] = payload.html
                        if (payload.rtf != null) map["rtf"] = payload.rtf
                        result.success(map)
                    }
                }
                "writeRich" -> {
                    val plainText = optionalStringArg(call, "plainText")
                    val html = optionalStringArg(call, "html")
                    val rtf = optionalStringArg(call, "rtf")
                    activeHost.writeRich(0L, RichClipboardPayload(plainText = plainText, html = html, rtf = rtf))
                    result.success(null)
                }
                "readImagePng" -> result.success(activeHost.readImagePng(0L))
                "writeImagePng" -> {
                    val png = call.argument<Any?>("png") as? ByteArray
                        ?: throw WireCodec.DirectException(
                            WireCodec.ModStatus.INVALID_ARG.code,
                            "writeImagePng requires ByteArray argument 'png'",
                        )
                    activeHost.writeImagePng(0L, png)
                    result.success(null)
                }
                "readFiles" -> result.success(activeHost.readFiles(0L))
                "writeFiles" -> {
                    val rawPaths = call.argument<Any?>("paths") as? List<*>
                        ?: throw WireCodec.DirectException(
                            WireCodec.ModStatus.INVALID_ARG.code,
                            "writeFiles requires List<String> argument 'paths'",
                        )
                    val paths = ArrayList<String>(rawPaths.size)
                    for (entry in rawPaths) {
                        if (entry !is String) {
                            throw WireCodec.DirectException(
                                WireCodec.ModStatus.INVALID_ARG.code,
                                "writeFiles entries must be strings",
                            )
                        }
                        paths.add(entry)
                    }
                    activeHost.writeFiles(0L, paths)
                    result.success(null)
                }
                "hasFormat" -> {
                    val formatName = call.argument<Any?>("format") as? String
                        ?: throw WireCodec.DirectException(
                            WireCodec.ModStatus.INVALID_ARG.code,
                            "hasFormat requires string argument 'format'",
                        )
                    val format = parseFormat(formatName)
                        ?: throw WireCodec.DirectException(
                            WireCodec.ModStatus.INVALID_ARG.code,
                            "unknown clipboard format '$formatName'",
                        )
                    result.success(activeHost.hasFormat(0L, format))
                }
                else -> result.notImplemented()
            }
        } catch (e: WireCodec.DirectException) {
            result.error("NV_${e.statusCode()}", e.message, null)
        } catch (e: Throwable) {
            result.error(
                "NV_${WireCodec.ModStatus.INTERNAL_ERROR.code}",
                e.message ?: "clipboard operation failed",
                null,
            )
        }
    }

    private fun optionalStringArg(call: MethodCall, key: String): String? {
        val raw = call.argument<Any?>(key) ?: return null
        return raw as? String ?: throw WireCodec.DirectException(
            WireCodec.ModStatus.INVALID_ARG.code,
            "writeRich argument '$key' must be a string or null",
        )
    }

    private fun parseFormat(name: String): ClipboardFormat? = when (name) {
        "plainText" -> ClipboardFormat.PlainText
        "html" -> ClipboardFormat.Html
        "rtf" -> ClipboardFormat.Rtf
        "imagePng" -> ClipboardFormat.ImagePng
        "fileList" -> ClipboardFormat.FileList
        else -> null
    }

    companion object {
        const val CHANNEL_NAME = "io.github.nativeview.clipboard/flutter"

        /**
         * Optional application-wide `content://` FileProvider URI resolver used when Flutter
         * instantiates [NvClipboardFlutterPlugin] via its default no-arg constructor.
         */
        @Volatile
        var defaultFileUriProvider: ((Context, File) -> Uri)? = null
    }
}
