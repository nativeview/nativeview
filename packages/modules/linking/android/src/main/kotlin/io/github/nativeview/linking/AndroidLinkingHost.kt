package io.github.nativeview.linking

import android.content.Context
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.hybrid.AppClipOverlayPosition
import io.github.nativeview.hybrid.LinkingProvider
import java.util.ArrayDeque

/**
 * Pure-Kotlin Android [LinkingProvider] delegating outgoing URL opens to [LinkingNative.Opener]
 * (backed by `Intent.ACTION_VIEW` / `PackageManager`) and enforcing single-source [UrlValidator]
 * rules and the contract's bounded per-surface incoming deep-link FIFO queue.
 */
class AndroidLinkingHost(
    private val opener: LinkingNative.Opener,
    private val onUrlReceived: (() -> Unit)? = null,
) : LinkingProvider {
    constructor(
        context: Context,
        onUrlReceived: (() -> Unit)? = null,
    ) : this(NativeLinkingHost.createIntentOpener(context), onUrlReceived)

    private data class Entry(val targetSurfaceId: Int, val url: String)

    private val lock = Any()
    private val queue = ArrayDeque<Entry>(UrlValidator.maxPendingUrls())

    override fun openUrl(surfaceToken: Long, url: String) {
        val validated = UrlValidator.validateOutgoingUrl(url, true)
        val status = opener.open(validated)
        if (status != WireCodec.ModStatus.OK.code) {
            throw DirectException(status, "openUrl failed with status $status")
        }
    }

    override fun canOpenUrl(surfaceToken: Long, url: String): Boolean {
        val validated = UrlValidator.validateOutgoingUrl(url, false)
        if (UrlValidator.isDangerousOutgoingUrl(validated)) return false
        return opener.canOpen(validated) == 1
    }

    override fun takePendingUrl(surfaceToken: Long): String? {
        val sid = (surfaceToken and 0xFFFF_FFFFL).toInt()
        synchronized(lock) {
            val iter = queue.iterator()
            while (iter.hasNext()) {
                val entry = iter.next()
                if (entry.targetSurfaceId == 0 || entry.targetSurfaceId == sid) {
                    iter.remove()
                    return entry.url
                }
            }
            return null
        }
    }

    override fun isAppClip(surfaceToken: Long): Boolean = false

    override fun presentAppClipOverlay(surfaceToken: Long, position: AppClipOverlayPosition) {
        throw DirectException(
            WireCodec.ModStatus.UNSUPPORTED.code,
            "App Clip overlay is only supported on iOS",
        )
    }

    override fun dismissAppClipOverlay(surfaceToken: Long) {
        throw DirectException(
            WireCodec.ModStatus.UNSUPPORTED.code,
            "App Clip overlay is only supported on iOS",
        )
    }

    /** Enqueues an inbound deep link for [targetSurfaceId] (`0` = broadcast) and invokes [onUrlReceived]. */
    fun handleIncomingUrl(raw: String, targetSurfaceId: Int = 0): Boolean {
        val validated = UrlValidator.validateContractUrl(raw) ?: return false
        synchronized(lock) {
            if (queue.size >= UrlValidator.maxPendingUrls()) {
                queue.removeFirst()
            }
            queue.addLast(Entry(targetSurfaceId, validated))
        }
        onUrlReceived?.invoke()
        return true
    }

    /** Idempotently enqueues a cold-start launch deep link for [targetSurfaceId] (`0` = broadcast). */
    fun deliverLaunchUrl(raw: String, targetSurfaceId: Int = 0): Boolean {
        val validated = UrlValidator.validateContractUrl(raw) ?: return false
        synchronized(lock) {
            val duplicate = queue.any { it.targetSurfaceId == targetSurfaceId && it.url == validated }
            if (!duplicate) {
                if (queue.size >= UrlValidator.maxPendingUrls()) {
                    queue.removeFirst()
                }
                queue.addLast(Entry(targetSurfaceId, validated))
            }
        }
        onUrlReceived?.invoke()
        return true
    }

    /** Drops every queued deep link targeted at [surfaceId] while retaining broadcast entries. */
    fun discardSurface(surfaceId: Int) {
        if (surfaceId == 0) return
        synchronized(lock) {
            queue.removeIf { it.targetSurfaceId == surfaceId }
        }
    }
}
