import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  DirectError,
  ModStatus,
  NvServiceRegistry,
  WireReader,
  WireWriter,
  type NvRawHostEvent,
  type NvServiceTransport,
} from '@nativeview/host';
import {
  AiAvailability,
  AiClient,
  AiLocality,
  AiMessageRole,
  AiMethods,
  WebAiHost,
  decodeAiGenerationRequestWire,
  decodeSmartReplyRequestWire,
  encodeAiCapabilitiesWire,
  encodeAiGenerationResponseWire,
  encodeSmartReplySuggestionWire,
  type AiCapabilities,
  type AiGenerationRequest,
  type AiGenerationResponse,
  type AiProvider,
  type SmartReplyRequest,
  type SmartReplySuggestion,
} from '../index.ts';

class MemoryAiProvider implements AiProvider {
  deferGenerate = false;
  lastCancelled = 0;
  private readonly pending = new Map<number, (err: Error) => void>();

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
      backendName: 'ts-memory-ai',
    };
  }

  generateText(request: AiGenerationRequest, requestId: number): Promise<AiGenerationResponse> {
    if (request.locality === AiLocality.RemoteOnly) {
      return Promise.reject(new DirectError(ModStatus.Unsupported, 'on-device only'));
    }
    if (this.deferGenerate) {
      return new Promise<AiGenerationResponse>((_resolve, reject) => {
        this.pending.set(requestId, reject);
      });
    }
    const last = request.messages.at(-1)?.content ?? 'empty';
    return Promise.resolve({
      text: `echo:${last}`,
      model: 'ts-memory-ai',
      finishReason: 'stop',
    });
  }

  suggestReplies(request: SmartReplyRequest): Promise<SmartReplySuggestion[]> {
    const limit = Math.max(1, request.maxSuggestions || 3);
    return Promise.resolve(
      [
        { text: 'Sounds good!', confidence: 0.9 },
        { text: 'Let me check.', confidence: 0.8 },
      ].slice(0, limit),
    );
  }

  cancel(requestId: number): void {
    this.lastCancelled = requestId;
    const reject = this.pending.get(requestId);
    if (reject) {
      this.pending.delete(requestId);
      reject(new DirectError(ModStatus.Cancelled, 'cancelled'));
    }
  }
}

class WireAiTransport implements NvServiceTransport {
  readonly backend = new MemoryAiProvider();

  invokeSync(serviceId: number, methodId: number): Uint8Array {
    if (serviceId !== AiClient.SERVICE_ID) {
      throw new DirectError(ModStatus.Unsupported, 'wrong service');
    }
    const w = new WireWriter();
    if (methodId === AiMethods.availability) {
      w.putU8(this.backend.availability());
      return w.toBytes();
    }
    if (methodId === AiMethods.capabilities) {
      encodeAiCapabilitiesWire(w, this.backend.capabilities());
      return w.toBytes();
    }
    throw new DirectError(ModStatus.Unsupported, 'unknown sync method');
  }

  async invokeAsync(serviceId: number, methodId: number, request: Uint8Array): Promise<Uint8Array> {
    if (serviceId !== AiClient.SERVICE_ID) {
      throw new DirectError(ModStatus.Unsupported, 'wrong service');
    }
    const r = new WireReader(request);
    const w = new WireWriter();
    if (methodId === AiMethods.generateText) {
      const req = decodeAiGenerationRequestWire(r);
      r.requireEnd();
      const resp = await this.backend.generateText(req, 1);
      encodeAiGenerationResponseWire(w, resp);
      return w.toBytes();
    }
    if (methodId === AiMethods.suggestReplies) {
      const req = decodeSmartReplyRequestWire(r);
      r.requireEnd();
      const list = await this.backend.suggestReplies(req);
      w.putLen(list.length);
      for (const item of list) encodeSmartReplySuggestionWire(w, item);
      return w.toBytes();
    }
    throw new DirectError(ModStatus.Unsupported, 'unknown async method');
  }

  async *events(_serviceId: number): AsyncIterable<NvRawHostEvent> {}
}

test('AiClient default registry, WebAiHost fallback, and AbortSignal cancellation', async () => {
  NvServiceRegistry.clear();
  try {
    // Real WebAiHost reports Unavailable cleanly when LanguageModel is absent.
    const webHost = new WebAiHost(undefined, {
      Unsupported: ModStatus.Unsupported,
      NotFound: ModStatus.NotFound,
      fail(code: number, message: string) {
        return new DirectError(code, message);
      },
    } as never);
    const webClient = AiClient.fromProvider(webHost);
    assert.equal(webClient.availability(), AiAvailability.Unavailable);
    assert.equal(webClient.capabilities().backendName, 'web-prompt-api');

    // Default registry + in-process MemoryAiProvider.
    const provider = new MemoryAiProvider();
    NvServiceRegistry.registerProvider(AiClient.SERVICE_ID, provider);
    const client = new AiClient();

    assert.equal(client.availability(), AiAvailability.Available);
    assert.equal(client.capabilities().backendName, 'ts-memory-ai');

    const gen = await client.generateText({
      systemPrompt: 'Be concise',
      messages: [{ role: AiMessageRole.User, content: 'Hello', sender: null, timestampMs: null }],
      maxTokens: 64,
      temperature: 0.2,
      locality: AiLocality.LocalOnly,
    });
    assert.equal(gen.text, 'echo:Hello');

    const replies = await client.suggestReplies({
      entries: [{ senderId: 'sam', senderName: 'Sam', text: 'Lunch?', isSelf: false, sentAtUnixMs: 1n }],
      maxSuggestions: 2,
      toneHint: 'casual',
      locality: null,
    });
    assert.deepEqual(
      replies.map((r) => r.text),
      ['Sounds good!', 'Let me check.'],
    );

    // AbortSignal cancels in-flight call.
    provider.deferGenerate = true;
    const ac = new AbortController();
    const pending = client.generateText(
      {
        systemPrompt: null,
        messages: [{ role: AiMessageRole.User, content: 'Slow', sender: null, timestampMs: null }],
        maxTokens: null,
        temperature: null,
        locality: null,
      },
      { signal: ac.signal },
    );
    ac.abort();
    await assert.rejects(
      () => pending,
      (err: unknown) => err instanceof DirectError && err.code === ModStatus.Cancelled,
    );
    assert.ok(provider.lastCancelled > 0);
  } finally {
    NvServiceRegistry.clear();
  }
});

test('AiClient wire transport round-trip', async () => {
  const tx = new WireAiTransport();
  const client = AiClient.fromTransport(tx);

  assert.equal(client.availability(), AiAvailability.Available);
  const gen = await client.generateText({
    systemPrompt: null,
    messages: [{ role: AiMessageRole.User, content: 'Wire', sender: null, timestampMs: null }],
    maxTokens: null,
    temperature: null,
    locality: null,
  });
  assert.equal(gen.text, 'echo:Wire');

  const replies = await client.suggestReplies({
    entries: [{ senderId: 'u1', senderName: null, text: 'Ping?', isSelf: false, sentAtUnixMs: 1n }],
    maxSuggestions: 1,
    toneHint: null,
    locality: null,
  });
  assert.deepEqual(
    replies.map((r) => r.text),
    ['Sounds good!'],
  );
});
