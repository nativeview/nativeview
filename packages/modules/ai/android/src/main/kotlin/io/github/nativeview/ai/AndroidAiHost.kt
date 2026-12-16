package io.github.nativeview.ai

import android.app.Person
import android.content.Context
import android.os.Build
import android.view.textclassifier.ConversationAction
import android.view.textclassifier.ConversationActions
import android.view.textclassifier.TextClassificationManager
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.AiAvailability
import io.github.nativeview.hybrid.AiCapabilities
import io.github.nativeview.hybrid.AiGenerationRequest
import io.github.nativeview.hybrid.AiGenerationResponse
import io.github.nativeview.hybrid.AiLocality
import io.github.nativeview.hybrid.HybridAiHost
import io.github.nativeview.hybrid.SmartReplyRequest
import io.github.nativeview.hybrid.SmartReplySuggestion
import java.time.Instant
import java.time.ZoneOffset
import java.time.ZonedDateTime
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.Future

/**
 * Android Direct-FFI AI host implementing [HybridAiHost].
 *
 * Uses Android API 29+ [TextClassificationManager.getTextClassifier] and
 * `suggestConversationActions(ConversationActions.Request)` for native on-device Smart Replies
 * without external ML dependencies. General text generation returns [WireCodec.ModStatus.UNSUPPORTED]
 * so `AiRouter` falls through to an LLM or ExecuTorch provider.
 */
class AndroidAiHost(
    private val context: Context,
    private val workerExecutor: ExecutorService = Executors.newSingleThreadExecutor { runnable ->
        Thread(runnable, "nv-ai-android-worker").apply { isDaemon = true }
    },
    private val ownsExecutor: Boolean = true,
) : HybridAiHost, AutoCloseable {

    private val activeTasks = ConcurrentHashMap<Long, Future<*>>()

    override fun availability(surfaceToken: Long): AiAvailability {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) {
            return AiAvailability.Unsupported
        }
        val manager = context.getSystemService(TextClassificationManager::class.java)
        return if (manager != null) AiAvailability.Available else AiAvailability.Unavailable
    }

    override fun capabilities(surfaceToken: Long): AiCapabilities {
        val smartReplySupported =
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q &&
                context.getSystemService(TextClassificationManager::class.java) != null
        return AiCapabilities(
            onDevice = true,
            supportsRemote = false,
            supportsTextGeneration = false,
            supportsSmartReply = smartReplySupported,
            supportsStreaming = false,
            backendName = "android-text-classifier",
        )
    }

    override fun generateText(
        surfaceToken: Long,
        requestId: Long,
        request: AiGenerationRequest,
        onDone: (Int, AiGenerationResponse?) -> Unit,
    ) {
        onDone(WireCodec.ModStatus.UNSUPPORTED.code, null)
    }

    override fun suggestReplies(
        surfaceToken: Long,
        requestId: Long,
        request: SmartReplyRequest,
        onDone: (Int, List<SmartReplySuggestion>?) -> Unit,
    ) {
        if (request.locality == AiLocality.RemoteOnly) {
            onDone(WireCodec.ModStatus.UNSUPPORTED.code, null)
            return
        }
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) {
            onDone(WireCodec.ModStatus.UNSUPPORTED.code, null)
            return
        }
        val manager = context.getSystemService(TextClassificationManager::class.java)
        if (manager == null) {
            onDone(WireCodec.ModStatus.NOT_FOUND.code, null)
            return
        }
        val entries = request.entries.filter { it.text.isNotBlank() }
        if (entries.isEmpty()) {
            onDone(WireCodec.ModStatus.OK.code, emptyList())
            return
        }

        val future = workerExecutor.submit {
            try {
                if (Thread.currentThread().isInterrupted) {
                    onDone(WireCodec.ModStatus.CANCELLED.code, null)
                    return@submit
                }
                val maxSuggestions = (if (request.maxSuggestions == 0) 3 else request.maxSuggestions)
                    .coerceIn(1, 8)
                val messages = entries.takeLast(10).map { entry ->
                    val author = if (entry.isSelf) {
                        ConversationActions.Message.PERSON_USER_SELF
                    } else {
                        Person.Builder()
                            .setKey(entry.senderId)
                            .setName(entry.senderName?.takeIf { it.isNotBlank() } ?: entry.senderId)
                            .build()
                    }
                    val builder = ConversationActions.Message.Builder(author)
                        .setText(entry.text)
                    if (entry.sentAtUnixMs > 0L) {
                        val refTime = ZonedDateTime.ofInstant(
                            Instant.ofEpochMilli(entry.sentAtUnixMs),
                            ZoneOffset.UTC,
                        )
                        builder.setReferenceTime(refTime)
                    }
                    builder.build()
                }

                val convReq = ConversationActions.Request.Builder(messages)
                    .setMaxSuggestions(maxSuggestions)
                    .setHints(listOf(ConversationActions.Request.HINT_FOR_IN_APP))
                    .build()

                val actions = manager.textClassifier.suggestConversationActions(convReq)
                if (Thread.currentThread().isInterrupted) {
                    onDone(WireCodec.ModStatus.CANCELLED.code, null)
                    return@submit
                }

                val suggestions = actions.conversationActions
                    .asSequence()
                    .filter { it.type == ConversationAction.TYPE_TEXT_REPLY }
                    .mapNotNull { action ->
                        val text = action.textReply?.toString()?.trim()
                        if (text.isNullOrEmpty()) null
                        else SmartReplySuggestion(
                            text = text,
                            confidence = action.confidenceScore,
                        )
                    }
                    .take(maxSuggestions)
                    .toList()

                onDone(WireCodec.ModStatus.OK.code, suggestions)
            } catch (_: Throwable) {
                onDone(WireCodec.ModStatus.INTERNAL_ERROR.code, null)
            } finally {
                if (requestId != 0L) {
                    activeTasks.remove(requestId)
                }
            }
        }
        if (requestId != 0L) {
            activeTasks[requestId] = future
        }
    }

    override fun cancel(surfaceToken: Long, requestId: Long) {
        if (requestId != 0L) {
            activeTasks.remove(requestId)?.cancel(true)
        }
    }

    override fun close() {
        for (task in activeTasks.values) {
            task.cancel(true)
        }
        activeTasks.clear()
        if (ownsExecutor) {
            workerExecutor.shutdownNow()
        }
    }
}
