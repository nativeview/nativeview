package io.github.nativeview.drag_out

import android.content.ClipData
import android.content.ClipDescription
import android.graphics.*
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.view.DragEvent
import android.view.View
import androidx.core.content.FileProvider
import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.hybrid.*
import java.io.File
import java.nio.ByteBuffer
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicInteger
import kotlin.math.ceil
import kotlin.math.roundToInt

/** Dedicated module FileProvider (avoids colliding with the app's own FileProvider). */
class DragOutFileProvider : FileProvider()

class AndroidDragOutHost(
    private val resolveAnchorView: () -> View?,
    private val fileProviderAuthority: String? = null,
    private val onSessionChanged: (DragOutSessionEvent) -> Unit = {},
) : DragOutProvider, AutoCloseable {

    private val lock = Any(); private val nextSessionId = AtomicInteger(1)
    private val mainHandler = Handler(Looper.getMainLooper()); private val io = Executors.newSingleThreadExecutor()
    @Volatile private var closed = false
    private val staging = LinkedHashMap<Long, (Int, DragOutResult?) -> Unit>(); private val tombstones = ArrayDeque<Long>()
    private var activeView: View? = null; private var activeSessionId = 0; private var activeRequestId = 0L
    private var activeCompletion: ((Int, DragOutResult?) -> Unit)? = null; private var activeTempFiles: List<File> = emptyList()
    private var detachListener: View.OnAttachStateChangeListener? = null

    override fun capabilities(surfaceToken: Long) = DragOutCapabilities(true, true, true, true, true, true, 0, 0)

    override fun startDrag(surfaceToken: Long, requestId: Long, request: DragOutRequest, onDone: (Int, DragOutResult?) -> Unit) {
        if (synchronized(lock) { closed || tombstones.remove(requestId) }) return onDone(ModStatus.CANCELLED.code, null)
        val view = resolveAnchorView() ?: return onDone(ModStatus.NOT_FOUND.code, null)
        if (!synchronized(lock) { if (closed || tombstones.remove(requestId)) false else { staging[requestId] = onDone; true } }) return onDone(ModStatus.CANCELLED.code, null)
        val ok = runCatching {
            io.execute {
                if (isStagingAborted(requestId)) return@execute
                val (status, clip, files) = stagePayload(view, request, requestId)
                if (isStagingAborted(requestId)) { deleteNow(files); return@execute }
                if (!mainHandler.post {
                    if (status != ModStatus.OK.code || clip == null) {
                        val cb = synchronized(lock) { staging.remove(requestId) }; deleteNow(files)
                        cb?.invoke(if (status != ModStatus.OK.code) status else ModStatus.INVALID_ARG.code, null)
                    } else beginUiDrag(view, requestId, request, clip, files)
                }) { deleteNow(files); synchronized(lock) { staging.remove(requestId) }?.invoke(ModStatus.CANCELLED.code, null) }
            }
        }.isSuccess
        if (!ok) synchronized(lock) { staging.remove(requestId) }?.invoke(ModStatus.CANCELLED.code, null)
    }

    override fun cancelDrag(surfaceToken: Long): Boolean {
        val (pending, view, sid) = synchronized(lock) { Triple(staging.values.toList().also { staging.clear() }, activeView, activeSessionId) }
        pending.forEach { it(ModStatus.CANCELLED.code, null) }
        if (view != null && sid != 0) cancelActiveOnView(view, sid)
        return pending.isNotEmpty() || (view != null && sid != 0)
    }

    override fun cancel(surfaceToken: Long, requestId: Long) {
        var stagedCb: ((Int, DragOutResult?) -> Unit)? = null; var view: View? = null; var sid = 0
        synchronized(lock) {
            stagedCb = staging.remove(requestId)
            if (stagedCb == null && activeRequestId == requestId && activeView != null && activeSessionId != 0) { view = activeView; sid = activeSessionId }
            else if (stagedCb == null && !closed && !tombstones.contains(requestId)) { if (tombstones.size >= MAX_TOMBSTONES) tombstones.removeFirst(); tombstones.addLast(requestId) }
        }
        stagedCb?.invoke(ModStatus.CANCELLED.code, null)
        if (view != null && sid != 0) cancelActiveOnView(view!!, sid)
    }

    override fun close() {
        val (pending, view, sid) = synchronized(lock) { closed = true; tombstones.clear(); Triple(staging.values.toList().also { staging.clear() }, activeView, activeSessionId) }
        pending.forEach { it(ModStatus.CANCELLED.code, null) }
        if (view != null && sid != 0) { if (!view.post { view.cancelDragAndDrop() }) runCatching { view.cancelDragAndDrop() }; settleActive(sid, DragOperation.None, true, 0f, 0f, true) }
        io.shutdownNow()
    }

    private fun isStagingAborted(id: Long) = synchronized(lock) { closed || !staging.containsKey(id) }
    private fun cancelActiveOnView(v: View, sid: Int) { if (!v.post { v.cancelDragAndDrop(); settleActive(sid, DragOperation.None, true, 0f, 0f, true) }) settleActive(sid, DragOperation.None, true, 0f, 0f, true) }

    private fun beginUiDrag(view: View, requestId: Long, request: DragOutRequest, clip: ClipData, tempFiles: List<File>) {
        var err = 0; var cb: ((Int, DragOutResult?) -> Unit)? = null; var sid = 0
        synchronized(lock) {
            cb = staging.remove(requestId) ?: return
            if (closed) err = ModStatus.CANCELLED.code else if (activeCompletion != null) err = ModStatus.INVALID_ARG.code
            else { sid = nextSessionId.getAndIncrement().let { if (it == 0) nextSessionId.getAndIncrement() else it }; activeView = view; activeSessionId = sid; activeRequestId = requestId; activeCompletion = cb; activeTempFiles = tempFiles }
        }
        if (err != 0) { deleteNow(tempFiles); cb?.invoke(err, null); return }
        val prev = view.getTag(TAG_PREV_LISTENER) as? View.OnDragListener
        val onDetach = object : View.OnAttachStateChangeListener {
            override fun onViewAttachedToWindow(v: View) = Unit
            override fun onViewDetachedFromWindow(v: View) { v.setOnDragListener(prev); settleActive(sid, DragOperation.None, true, 0f, 0f, true) }
        }
        synchronized(lock) { if (activeSessionId == sid) detachListener = onDetach }
        view.addOnAttachStateChangeListener(onDetach)
        view.setOnDragListener { v, ev ->
            if (ev.action == DragEvent.ACTION_DRAG_STARTED) onSessionChanged(DragOutSessionEvent(sid, DragOutPhase.Started, DragOperation.None, 0, 0, request.originX, request.originY))
            else if (ev.action == DragEvent.ACTION_DRAG_ENDED) { v.setOnDragListener(prev); settleActive(sid, if (ev.result) preferredOp(request.allowedOperations) else DragOperation.None, !ev.result, ev.x, ev.y, false) }
            prev?.onDrag(v, ev) ?: true
        }
        if (!view.startDragAndDrop(clip, buildShadow(view, request.preview, request.items.size), null, View.DRAG_FLAG_GLOBAL or View.DRAG_FLAG_GLOBAL_URI_READ)) {
            view.setOnDragListener(prev); view.removeOnAttachStateChangeListener(onDetach)
            val failed = synchronized(lock) { if (activeSessionId != sid) null else activeCompletion.also { activeCompletion = null; activeSessionId = 0; activeRequestId = 0L; activeView = null; detachListener = null; activeTempFiles = emptyList() } }
            deleteNow(tempFiles); failed?.invoke(ModStatus.IO_ERROR.code, null)
        }
    }

    private fun settleActive(sid: Int, op: DragOperation, cancelled: Boolean, x: Float, y: Float, immediateCleanup: Boolean) {
        var done: ((Int, DragOutResult?) -> Unit)? = null; var view: View? = null; var dl: View.OnAttachStateChangeListener? = null; var files: List<File> = emptyList()
        synchronized(lock) {
            if (activeSessionId != sid) return; done = activeCompletion ?: return; view = activeView; dl = detachListener; files = activeTempFiles
            activeCompletion = null; activeSessionId = 0; activeRequestId = 0L; activeView = null; detachListener = null; activeTempFiles = emptyList()
        }
        if (view != null && dl != null) { if (Looper.myLooper() == Looper.getMainLooper()) view!!.removeOnAttachStateChangeListener(dl) else view!!.post { view!!.removeOnAttachStateChangeListener(dl) } }
        if (immediateCleanup) deleteNow(files) else if (files.isNotEmpty()) mainHandler.postDelayed({ deleteNow(files) }, TEMP_CLEANUP_DELAY_MS)
        val accepted = !cancelled && op != DragOperation.None; val finalOp = if (accepted) op else DragOperation.None
        onSessionChanged(DragOutSessionEvent(sid, if (accepted) DragOutPhase.Ended else DragOutPhase.Cancelled, finalOp, 0, 0, x, y))
        done?.invoke(ModStatus.OK.code, DragOutResult(sid, finalOp, accepted, !accepted, 0))
    }

    private fun localPath(raw: String?): String? {
        if (raw.isNullOrEmpty() || raw.length > 4096) return null
        val path = if (raw.startsWith("file:", true)) Uri.parse(raw).takeIf { it.scheme.equals("file", true) && (it.host.isNullOrEmpty() || it.host.equals("localhost", true)) }?.path ?: return null else raw
        if (path.split('/', '\\').any { it == ".." } || path.any { it.code < 0x20 || it.code == 0x7F }) return null
        return if (path.startsWith("/") || (path.length >= 3 && path[1] == ':')) path else null
    }
    private fun allowedUri(u: String) = u.length > 7 && u.none { it.code < 0x20 || it.code == 0x7F } && (u.startsWith("https://", true) || u.startsWith("http://", true) || u.startsWith("mailto:", true))
    private fun safeName(n: String) = n.isNotEmpty() && n.toByteArray(Charsets.UTF_8).size <= 255 && n != "." && n != ".." && n.none { it.code < 0x20 || it.code == 0x7F || it == '/' || it == '\\' || it == ':' }
    private fun stagedName(name: String): String {
        val prefix = "${System.nanoTime()}_"; val budget = 255 - prefix.length; val sb = StringBuilder(prefix)
        var used = 0; var i = 0
        while (i < name.length) {
            val cp = name.codePointAt(i); val b = if (cp <= 0x7F) 1 else if (cp <= 0x7FF) 2 else if (cp <= 0xFFFF) 3 else 4
            if (used + b > budget) break; sb.appendCodePoint(cp); used += b; i += Character.charCount(cp)
        }
        return sb.toString()
    }

    private fun stagePayload(view: View, request: DragOutRequest, requestId: Long): Triple<Int, ClipData?, List<File>> {
        val ctx = view.context; val auth = fileProviderAuthority ?: "${ctx.packageName}.nv.dragout.fileprovider"
        val cacheDir = File(ctx.cacheDir, "nv_drag_out").apply { mkdirs() }
        val mimes = linkedSetOf<String>(); val items = mutableListOf<ClipData.Item>(); val tempFiles = mutableListOf<File>()
        fun addStaged(file: File, mime: String): Int {
            val uri = runCatching { FileProvider.getUriForFile(ctx, auth, file) }.getOrNull() ?: return ModStatus.PERMISSION_DENIED.code
            mimes.add(mime.ifEmpty { "application/octet-stream" }); items.add(ClipData.Item(uri)); return ModStatus.OK.code
        }
        for (item in request.items) {
            if (isStagingAborted(requestId)) return Triple(ModStatus.CANCELLED.code, null, tempFiles)
            if (item.filename != null && !safeName(item.filename!!)) return Triple(ModStatus.INVALID_ARG.code, null, tempFiles)
            when (item.kind) {
                DragItemKind.Text -> {
                    val text = item.text ?: return Triple(ModStatus.INVALID_ARG.code, null, tempFiles)
                    val mime = item.mimeType.ifEmpty { ClipDescription.MIMETYPE_TEXT_PLAIN }; mimes.add(mime)
                    items.add(if (mime.equals("text/html", true)) ClipData.Item(text, text) else ClipData.Item(text))
                }
                DragItemKind.Uri -> {
                    val raw = item.text ?: return Triple(ModStatus.INVALID_ARG.code, null, tempFiles)
                    if (!allowedUri(raw)) return Triple(ModStatus.INVALID_ARG.code, null, tempFiles)
                    mimes.add(ClipDescription.MIMETYPE_TEXT_URILIST); items.add(ClipData.Item(Uri.parse(raw)))
                }
                DragItemKind.File -> {
                    val path = localPath(item.text) ?: return Triple(ModStatus.INVALID_ARG.code, null, tempFiles)
                    val src = File(path); if (!src.isFile || !src.canRead()) return Triple(ModStatus.NOT_FOUND.code, null, tempFiles)
                    val name = item.filename ?: src.name; if (!safeName(name)) return Triple(ModStatus.INVALID_ARG.code, null, tempFiles)
                    val staged = File(cacheDir, stagedName(name)); tempFiles.add(staged)
                    if (runCatching { src.copyTo(staged, overwrite = true) }.isFailure) return Triple(ModStatus.IO_ERROR.code, null, tempFiles)
                    val st = addStaged(staged, item.mimeType); if (st != ModStatus.OK.code) return Triple(st, null, tempFiles)
                }
                DragItemKind.Image, DragItemKind.Bytes -> {
                    if (item.bytes.isEmpty()) return Triple(ModStatus.INVALID_ARG.code, null, tempFiles)
                    val name = item.filename ?: if (item.kind == DragItemKind.Image) "drag_image.png" else "drag_data.bin"
                    if (!safeName(name)) return Triple(ModStatus.INVALID_ARG.code, null, tempFiles)
                    val out = File(cacheDir, stagedName(name)); tempFiles.add(out)
                    if (runCatching { out.writeBytes(item.bytes) }.isFailure) return Triple(ModStatus.IO_ERROR.code, null, tempFiles)
                    val st = addStaged(out, item.mimeType); if (st != ModStatus.OK.code) return Triple(st, null, tempFiles)
                }
            }
        }
        if (items.isEmpty()) return Triple(ModStatus.INVALID_ARG.code, null, tempFiles)
        val clip = ClipData(ClipDescription("NativeViewDragOut", mimes.toTypedArray()), items.first())
        for (i in 1 until items.size) clip.addItem(items[i])
        return Triple(ModStatus.OK.code, clip, tempFiles)
    }

    private fun buildShadow(view: View, preview: DragPreview?, itemCount: Int): View.DragShadowBuilder = when (preview?.kind) {
        DragPreviewKind.RgbaImage -> if (preview.width > 0 && preview.height > 0 && preview.width.toLong() * preview.height.toLong() * 4L == preview.bytes.size.toLong()) {
            Bitmap.createBitmap(preview.width, preview.height, Bitmap.Config.ARGB_8888).apply { copyPixelsFromBuffer(ByteBuffer.wrap(preview.bytes)) }
                .let { BitmapShadow(it, preview.hotspotX.roundToInt(), preview.hotspotY.roundToInt()) }
        } else View.DragShadowBuilder(view)
        DragPreviewKind.EncodedImage -> BitmapFactory.decodeByteArray(preview.bytes, 0, preview.bytes.size)?.let { BitmapShadow(it, preview.hotspotX.roundToInt(), preview.hotspotY.roundToInt()) } ?: View.DragShadowBuilder(view)
        DragPreviewKind.LabelBadge -> preview.label?.takeIf { it.isNotEmpty() }?.let { l ->
            val b = if (preview.badgeCount > 0) preview.badgeCount else if (itemCount > 1) itemCount else 0
            BadgeShadow(if (b > 1) "$l ($b)" else l, view.resources.displayMetrics.density)
        } ?: View.DragShadowBuilder(view)
        else -> View.DragShadowBuilder(view)
    }
    private fun preferredOp(m: Int) = if ((m and 1) != 0) DragOperation.Copy else if ((m and 2) != 0) DragOperation.Move else if ((m and 4) != 0) DragOperation.Link else DragOperation.None
    private fun deleteNow(files: List<File>) = files.forEach { runCatching { it.delete() } }

    private class BitmapShadow(private val bmp: Bitmap, private val hx: Int, private val hy: Int) : View.DragShadowBuilder() {
        override fun onProvideShadowMetrics(s: Point, t: Point) { s.set(bmp.width, bmp.height); t.set(hx.coerceIn(0, bmp.width), hy.coerceIn(0, bmp.height)) }
        override fun onDrawShadow(c: Canvas) { c.drawBitmap(bmp, 0f, 0f, null) }
    }
    private class BadgeShadow(private val label: String, density: Float) : View.DragShadowBuilder() {
        private val bg = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = Color.argb(235, 24, 24, 27) }
        private val fg = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = Color.WHITE; textSize = 13f * density }
        private val padX = 12f * density; private val w = ceil(fg.measureText(label) + padX * 2f).toInt().coerceAtLeast(32)
        private val h = ceil((fg.fontMetrics.descent - fg.fontMetrics.ascent) + 16f * density).toInt().coerceAtLeast(28)
        override fun onProvideShadowMetrics(s: Point, t: Point) { s.set(w, h); t.set(w / 2, h / 2) }
        override fun onDrawShadow(c: Canvas) { c.drawRoundRect(RectF(0f, 0f, w.toFloat(), h.toFloat()), h * 0.5f, h * 0.5f, bg); c.drawText(label, padX, (h - fg.fontMetrics.ascent - fg.fontMetrics.descent) * 0.5f, fg) }
    }
    companion object { private const val TAG_PREV_LISTENER = 0x4E56444F; private const val TEMP_CLEANUP_DELAY_MS = 15_000L; private const val MAX_TOMBSTONES = 256 }
}
