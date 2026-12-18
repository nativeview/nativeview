import { NvServiceRegistry } from '@nativeview/host';
import {
  AiAvailability,
  AiClient,
  AiLocality,
  AiMessageRole,
  type AiCapabilities,
  type AiGenerationRequest,
  type AiGenerationResponse,
  type AiProvider,
  type SmartReplyRequest,
  type SmartReplySuggestion,
} from '../../js/index.ts';

class DemoAiProvider implements AiProvider {
  availability(): AiAvailability {
    return AiAvailability.Available;
  }

  capabilities(): AiCapabilities {
    return {
      onDevice: true,
      supportsRemote: false,
      supportsTextGeneration: true,
      supportsSmartReply: true,
      supportsStreaming: false,
      backendName: 'demo-ai',
    };
  }

  generateText(request: AiGenerationRequest): AiGenerationResponse {
    const prompt = request.messages.at(-1)?.content ?? '';
    return { text: `Summary: ${prompt}`, model: 'demo-ai', finishReason: 'stop' };
  }

  suggestReplies(_request: SmartReplyRequest): SmartReplySuggestion[] {
    return [{ text: 'Sounds good!', confidence: 0.9 }];
  }
}

async function main(): Promise<void> {
  NvServiceRegistry.registerProvider(AiClient.SERVICE_ID, new DemoAiProvider());
  try {
    // #region quickstart
    const ai = new AiClient();

    if (ai.availability() !== AiAvailability.Available) return;

    const response = await ai.generateText({
      systemPrompt: 'Be concise.',
      messages: [{ role: AiMessageRole.User, content: 'Summarize release notes', sender: null, timestampMs: null }],
      maxTokens: null,
      temperature: null,
      locality: AiLocality.PreferLocal,
    });
    // #endregion quickstart

    if (response.text !== 'Summary: Summarize release notes') {
      throw new Error(`unexpected response: ${response.text}`);
    }
    console.log(`TypeScript AiClient example passed: output=${response.text}`);
  } finally {
    NvServiceRegistry.clear();
  }
}

await main();
