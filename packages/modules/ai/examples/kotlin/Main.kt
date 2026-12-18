package io.github.nativeview.ai.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.AiAvailability
import io.github.nativeview.hybrid.AiCapabilities
import io.github.nativeview.hybrid.AiClient
import io.github.nativeview.hybrid.AiDirectConstants
import io.github.nativeview.hybrid.AiGenerationRequest
import io.github.nativeview.hybrid.AiGenerationResponse
import io.github.nativeview.hybrid.AiLocality
import io.github.nativeview.hybrid.AiMessage
import io.github.nativeview.hybrid.AiMessageRole
import io.github.nativeview.hybrid.AiProvider
import io.github.nativeview.hybrid.SmartReplyRequest
import io.github.nativeview.hybrid.SmartReplySuggestion
import kotlinx.coroutines.runBlocking

private class DemoAiProvider : AiProvider {
    override fun availability(surfaceToken: Long) = AiAvailability.Available

    override fun capabilities(surfaceToken: Long) = AiCapabilities(
        onDevice = true,
        supportsRemote = false,
        supportsTextGeneration = true,
        supportsSmartReply = true,
        supportsStreaming = false,
        backendName = "demo-ai",
    )

    override fun generateText(
        surfaceToken: Long,
        requestId: Long,
        request: AiGenerationRequest,
        onDone: (Int, AiGenerationResponse?) -> Unit,
    ) {
        val prompt = request.messages.lastOrNull()?.content ?: ""
        onDone(
            WireCodec.ModStatus.OK.code,
            AiGenerationResponse(text = "Summary: $prompt", model = "demo-ai", finishReason = "stop"),
        )
    }

    override fun suggestReplies(
        surfaceToken: Long,
        requestId: Long,
        request: SmartReplyRequest,
        onDone: (Int, List<SmartReplySuggestion>?) -> Unit,
    ) {
        onDone(WireCodec.ModStatus.OK.code, listOf(SmartReplySuggestion(text = "Sounds good!", confidence = 0.9f)))
    }
}

fun main() = runBlocking {
    NvServiceRegistry.registerProvider(AiDirectConstants.SERVICE_ID, DemoAiProvider())
    try {
        // #region quickstart
        val ai = AiClient()

        if (ai.availability() != AiAvailability.Available) return@runBlocking

        val response = ai.generateText(
            AiGenerationRequest(
                systemPrompt = "Be concise.",
                messages = listOf(AiMessage(role = AiMessageRole.User, content = "Summarize release notes")),
                locality = AiLocality.PreferLocal,
            )
        )
        // #endregion quickstart

        check(response.text == "Summary: Summarize release notes")
        println("Kotlin AiClient example passed: output=${response.text}")
    } finally {
        NvServiceRegistry.clear()
    }
}
