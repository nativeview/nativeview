import assert from 'node:assert/strict';
import test from 'node:test';

import { WebAiHost } from './host.js';

const mockRuntime = {
  InvalidArg: -1,
  NotFound: -2,
  Unsupported: -3,
  fail(code, message) {
    const err = new Error(message);
    err.code = code;
    return err;
  },
};

test('reports Unavailable when LanguageModel is absent', () => {
  delete globalThis.LanguageModel;
  const host = new WebAiHost(null, mockRuntime);
  assert.equal(host.availability(), 3);
  assert.equal(host.capabilities().supportsTextGeneration, false);
  assert.equal(host.capabilities().supportsRemote, false);
});

test('generates text and smart replies via LanguageModel Prompt API', async () => {
  let destroyed = false;
  globalThis.LanguageModel = {
    async availability() {
      return 'available';
    },
    async create() {
      return {
        async prompt(input) {
          if (input.includes('Suggested replies for Me:')) {
            return '1. Sounds great!\n2. Let me check.\n- Sounds great!\n';
          }
          return 'Hello from Prompt API';
        },
        destroy() {
          destroyed = true;
        },
      };
    },
  };

  try {
    const host = new WebAiHost(null, mockRuntime);
    assert.equal(host.availability(), 3);
    await host.refreshAvailability();
    assert.equal(host.availability(), 0);
    assert.equal(host.capabilities().supportsTextGeneration, true);

    const gen = await host.generateText({
      systemPrompt: 'Be brief',
      messages: [{ role: 1, content: 'Hi', sender: null, timestampMs: null }],
      maxTokens: 32,
      temperature: 0.2,
      locality: 0,
    });
    assert.equal(gen.text, 'Hello from Prompt API');
    assert.equal(gen.model, 'chrome-language-model');
    assert.equal(destroyed, true);

    await assert.rejects(
      () =>
        host.generateText({
          systemPrompt: null,
          messages: [{ role: 1, content: 'Hi', sender: null, timestampMs: null }],
          maxTokens: null,
          temperature: null,
          locality: 3,
        }),
      (err) => err && err.code === mockRuntime.Unsupported,
    );

    const replies = await host.suggestReplies({
      entries: [{ senderId: 'u1', senderName: 'Alex', text: 'Lunch at noon?', isSelf: false, sentAtUnixMs: 1 }],
      maxSuggestions: 3,
      toneHint: 'casual',
      locality: null,
    });
    assert.deepEqual(
      replies.map((r) => r.text),
      ['Sounds great!', 'Let me check.'],
    );
  } finally {
    delete globalThis.LanguageModel;
  }
});
