package io.github.nativeview.print

import android.app.Activity
import android.content.Context
import android.graphics.pdf.PdfRenderer
import android.os.*
import android.print.*
import android.print.pdf.PrintedPdfDocument
import android.view.View
import android.view.ViewGroup
import android.webkit.*
import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.hybrid.*
import java.io.File
import java.io.FileOutputStream
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.math.roundToInt

private const val MAX_PDF_BYTES = 64 * 1024 * 1024
private const val MAX_HTML_BYTES = 16 * 1024 * 1024
private const val HTML_LOAD_TIMEOUT_MS = 30_000L

class AndroidPrintHost(private val activity: Activity) : PrintProvider {
    private val mainHandler = Handler(Looper.getMainLooper())
    private var activeId: Long? = null
    private var activeJob: PrintJob? = null
    private var activeWebView: WebView? = null
    private var activeTimeout: Runnable? = null
    private var activeDone: ((Int, PrintResult?) -> Unit)? = null

    override fun capabilities(surfaceToken: Long): PrintCapabilities {
        val ok = activity.getSystemService(Context.PRINT_SERVICE) is PrintManager
        return PrintCapabilities(ok, ok, ok, ok, ok, ok)
    }

    private fun validate(opts: PrintOptions): Boolean {
        if (opts.copies !in 1..999) return false
        val ms = listOf(opts.margins.topPt, opts.margins.rightPt, opts.margins.bottomPt, opts.margins.leftPt)
        if (ms.any { !it.isFinite() || it < 0.0 || it > 6480.0 }) return false
        return opts.paperSize != PaperSize.Custom || (opts.customWidthPt.isFinite() && opts.customHeightPt.isFinite() &&
            opts.customWidthPt in 72.0..14400.0 && opts.customHeightPt in 72.0..14400.0)
    }

    private fun buildAttributes(opts: PrintOptions): PrintAttributes {
        val mediaMils = { pt: Double -> ((pt / 72.0) * 1000.0).roundToInt().coerceAtLeast(1000) }
        val marginMils = { pt: Double -> ((pt / 72.0) * 1000.0).roundToInt().coerceAtLeast(0) }
        val base = when (opts.paperSize) {
            PaperSize.A4 -> PrintAttributes.MediaSize.ISO_A4
            PaperSize.Letter -> PrintAttributes.MediaSize.NA_LETTER
            PaperSize.Legal -> PrintAttributes.MediaSize.NA_LEGAL
            PaperSize.A5 -> PrintAttributes.MediaSize.ISO_A5
            PaperSize.Custom -> PrintAttributes.MediaSize("NV_CUSTOM", "Custom", mediaMils(opts.customWidthPt), mediaMils(opts.customHeightPt))
        }
        val media = if (opts.orientation == Orientation.Landscape) base.asLandscape() else base.asPortrait()
        val color = if (opts.colorMode == ColorMode.Monochrome) PrintAttributes.COLOR_MODE_MONOCHROME else PrintAttributes.COLOR_MODE_COLOR
        val duplex = when (opts.duplex) {
            DuplexMode.LongEdge -> PrintAttributes.DUPLEX_MODE_LONG_EDGE
            DuplexMode.ShortEdge -> PrintAttributes.DUPLEX_MODE_SHORT_EDGE
            DuplexMode.None -> PrintAttributes.DUPLEX_MODE_NONE
        }
        val margins = PrintAttributes.Margins(marginMils(opts.margins.leftPt), marginMils(opts.margins.topPt),
            marginMils(opts.margins.rightPt), marginMils(opts.margins.bottomPt))
        return PrintAttributes.Builder().setMediaSize(media).setColorMode(color).setDuplexMode(duplex).setMinMargins(margins).build()
    }

    private fun destroyWebView(wv: WebView?) {
        if (wv != null) { (wv.parent as? ViewGroup)?.removeView(wv); wv.destroy() }
    }

    private fun settle(id: Long, status: Int, result: PrintResult?) {
        if (activeId != id) return
        val done = activeDone
        val wv = activeWebView
        activeTimeout?.let { mainHandler.removeCallbacks(it) }
        activeId = null; activeJob = null; activeWebView = null; activeTimeout = null; activeDone = null
        destroyWebView(wv)
        done?.invoke(status, result)
    }

    private fun wrapAdapter(id: Long, inner: PrintDocumentAdapter, ownedWebView: WebView? = null): PrintDocumentAdapter = object : PrintDocumentAdapter() {
        override fun onStart() = inner.onStart()
        override fun onLayout(o: PrintAttributes?, n: PrintAttributes, s: CancellationSignal?, c: LayoutResultCallback, e: Bundle?) = inner.onLayout(o, n, s, c, e)
        override fun onWrite(p: Array<out PageRange>, d: ParcelFileDescriptor, s: CancellationSignal?, c: WriteResultCallback) = inner.onWrite(p, d, s, c)
        override fun onFinish() {
            inner.onFinish()
            activity.runOnUiThread {
                val job = activeJob
                val cancelled = job?.isCancelled == true
                destroyWebView(ownedWebView)
                settle(id, ModStatus.OK.code, PrintResult(if (cancelled) PrintOutcome.Cancelled else PrintOutcome.Completed, job?.id?.toString()))
            }
        }
    }

    private fun startJob(id: Long, opts: PrintOptions, onDone: (Int, PrintResult?) -> Unit, makeAdapter: () -> PrintDocumentAdapter) {
        activity.runOnUiThread {
            if (!validate(opts) || activeId != null || activity.isDestroyed) { onDone(ModStatus.INVALID_ARG.code, null); return@runOnUiThread }
            val pm = activity.getSystemService(Context.PRINT_SERVICE) as? PrintManager ?: run { onDone(ModStatus.UNSUPPORTED.code, null); return@runOnUiThread }
            val name = opts.jobName.ifBlank { "Document" }
            activeId = id; activeDone = onDone
            try { activeJob = pm.print(name, wrapAdapter(id, makeAdapter()), buildAttributes(opts)) }
            catch (_: Exception) { settle(id, ModStatus.IO_ERROR.code, null) }
        }
    }

    override fun printCurrent(surfaceToken: Long, requestId: Long, options: PrintOptions, onDone: (Int, PrintResult?) -> Unit) {
        val name = options.jobName.ifBlank { "Document" }
        startJob(requestId, options, onDone) {
            object : PrintDocumentAdapter() {
                private var pdf: PrintedPdfDocument? = null
                override fun onLayout(oldA: PrintAttributes?, newA: PrintAttributes, sig: CancellationSignal?, cb: LayoutResultCallback, ex: Bundle?) {
                    if (sig?.isCanceled == true) { cb.onLayoutCancelled(); return }
                    pdf = PrintedPdfDocument(activity, newA)
                    cb.onLayoutFinished(PrintDocumentInfo.Builder("$name.pdf").setContentType(PrintDocumentInfo.CONTENT_TYPE_DOCUMENT).setPageCount(1).build(), true)
                }
                override fun onWrite(pages: Array<out PageRange>, dest: ParcelFileDescriptor, sig: CancellationSignal?, cb: WriteResultCallback) {
                    val doc = pdf ?: run { cb.onWriteFailed("Not laid out"); return }
                    try {
                        val page = doc.startPage(0); activity.window.decorView.draw(page.canvas); doc.finishPage(page)
                        FileOutputStream(dest.fileDescriptor).use { doc.writeTo(it) }
                        cb.onWriteFinished(arrayOf(PageRange.ALL_PAGES))
                    } catch (e: Exception) { cb.onWriteFailed(e.message) }
                    finally { doc.close(); pdf = null }
                }
            }
        }
    }

    override fun printPdf(surfaceToken: Long, requestId: Long, pdfBytes: ByteArray, options: PrintOptions, onDone: (Int, PrintResult?) -> Unit) {
        if (pdfBytes.size < 8 || pdfBytes.size > MAX_PDF_BYTES || !pdfBytes.copyOfRange(0, 5).contentEquals("%PDF-".toByteArray())) {
            onDone(ModStatus.INVALID_ARG.code, null); return
        }
        val name = options.jobName.ifBlank { "Document" }
        startJob(requestId, options, onDone) {
            object : PrintDocumentAdapter() {
                override fun onLayout(oldA: PrintAttributes?, newA: PrintAttributes, sig: CancellationSignal?, cb: LayoutResultCallback, ex: Bundle?) {
                    if (sig?.isCanceled == true) { cb.onLayoutCancelled(); return }
                    cb.onLayoutFinished(PrintDocumentInfo.Builder("$name.pdf").setContentType(PrintDocumentInfo.CONTENT_TYPE_DOCUMENT).setPageCount(countPdfPages(pdfBytes)).build(), false)
                }
                override fun onWrite(pages: Array<out PageRange>, dest: ParcelFileDescriptor, sig: CancellationSignal?, cb: WriteResultCallback) {
                    if (sig?.isCanceled == true) { cb.onWriteCancelled(); return }
                    try { FileOutputStream(dest.fileDescriptor).use { it.write(pdfBytes) }; cb.onWriteFinished(arrayOf(PageRange.ALL_PAGES)) }
                    catch (e: Exception) { cb.onWriteFailed(e.message) }
                }
            }
        }
    }

    private fun countPdfPages(bytes: ByteArray): Int {
        val tmp = File.createTempFile("nv-print-", ".pdf", activity.cacheDir)
        return try {
            tmp.writeBytes(bytes)
            ParcelFileDescriptor.open(tmp, ParcelFileDescriptor.MODE_READ_ONLY).use { pfd -> PdfRenderer(pfd).use { it.pageCount.coerceAtLeast(1) } }
        } catch (_: Exception) { PrintDocumentInfo.PAGE_COUNT_UNKNOWN }
        finally { tmp.delete() }
    }

    override fun printHtml(surfaceToken: Long, requestId: Long, html: String, options: PrintOptions, onDone: (Int, PrintResult?) -> Unit) {
        if (html.isBlank() || html.toByteArray().size > MAX_HTML_BYTES) { onDone(ModStatus.INVALID_ARG.code, null); return }
        activity.runOnUiThread {
            if (!validate(options) || activeId != null || activity.isDestroyed) { onDone(ModStatus.INVALID_ARG.code, null); return@runOnUiThread }
            val pm = activity.getSystemService(Context.PRINT_SERVICE) as? PrintManager ?: run { onDone(ModStatus.UNSUPPORTED.code, null); return@runOnUiThread }
            val webView = WebView(activity).apply {
                visibility = View.INVISIBLE; alpha = 0f; isClickable = false; isFocusable = false
                importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
            }
            (activity.window.decorView as? ViewGroup)?.addView(webView, ViewGroup.LayoutParams(595, 842))
            val fired = AtomicBoolean(false)
            val timeout = Runnable { if (fired.compareAndSet(false, true)) settle(requestId, ModStatus.IO_ERROR.code, null) }
            activeId = requestId; activeWebView = webView; activeTimeout = timeout; activeDone = onDone
            mainHandler.postDelayed(timeout, HTML_LOAD_TIMEOUT_MS)
            webView.webViewClient = object : WebViewClient() {
                override fun onPageFinished(view: WebView, url: String?) {
                    if (!fired.compareAndSet(false, true) || activeId != requestId) return
                    mainHandler.removeCallbacks(timeout); activeTimeout = null
                    val name = options.jobName.ifBlank { "Document" }
                    try {
                        val adapter = wrapAdapter(requestId, view.createPrintDocumentAdapter(name), view)
                        activeJob = pm.print(name, adapter, buildAttributes(options))
                        activeWebView = null
                    } catch (_: Exception) { settle(requestId, ModStatus.IO_ERROR.code, null) }
                }
                override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
                    if (request.isForMainFrame && fired.compareAndSet(false, true)) settle(requestId, ModStatus.IO_ERROR.code, null)
                }
                override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
                    fired.set(true); activeJob?.cancel()
                    settle(requestId, ModStatus.IO_ERROR.code, null)
                    return true
                }
            }
            webView.loadDataWithBaseURL(null, html, "text/html", "UTF-8", null)
        }
    }

    override fun cancelActive(surfaceToken: Long) {
        activity.runOnUiThread { activeJob?.cancel(); activeId?.let { settle(it, ModStatus.CANCELLED.code, null) } }
    }

    override fun cancel(surfaceToken: Long, requestId: Long) {
        activity.runOnUiThread { if (activeId == requestId) { activeJob?.cancel(); settle(requestId, ModStatus.CANCELLED.code, null) } }
    }
}
