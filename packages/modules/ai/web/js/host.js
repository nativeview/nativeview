// @ts-check
/**
 * Browser implementation of the `Ai` hybrid module (`impl = "host"`), bound to Rust by
 * `nativeview_ai::export_ai_web_host!`.
 *
 * Bridges Chrome's built-in Prompt API (`globalThis.LanguageModel` or `globalThis.ai?.languageModel`)
 * and returns `AiAvailability.Unavailable` cleanly when the browser does not expose it.
 */

/** @typedef {import('../ts/ai_hybrid.generated.js').HybridAiHost} HybridAiHost */
/** @typedef {import('../ts/ai_hybrid.generated.js').AiAvailability} AiAvailability */
/** @typedef {import('../ts/ai_hybrid.generated.js').AiCapabilities} AiCapabilities */
/** @typedef {import('../ts/ai_hybrid.generated.js').AiGenerationRequest} AiGenerationRequest */
/** @typedef {import('../ts/ai_hybrid.generated.js').AiGenerationResponse} AiGenerationResponse */
/** @typedef {import('../ts/ai_hybrid.generated.js').SmartReplyRequest} SmartReplyRequest */
/** @typedef {import('../ts/ai_hybrid.generated.js').SmartReplySuggestion} SmartReplySuggestion */
/** @typedef {import('@nativeview/host').HybridHostRuntime} HybridHostRuntime */

const AVAIL_AVAILABLE = /** @type {AiAvailability} */ (0);
const AVAIL_DOWNLOADABLE = /** @type {AiAvailability} */ (1);
const AVAIL_DOWNLOADING = /** @type {AiAvailability} */ (2);
const AVAIL_UNAVAILABLE = /** @type {AiAvailability} */ (3);
const AVAIL_UNSUPPORTED = /** @type {AiAvailability} */ (4);

const LOCALITY_REMOTE_ONLY = 3;

/**
 * @typedef {{
 *   availability?: () => Promise<string>,
 *   capabilities?: () => Promise<{ available?: string }>,
 *   create: (opts?: Record<string, unknown>) => Promise<{
 *     prompt: (input: string) => Promise<string>,
 *     destroy?: () => void
 *   }>
 * }} ChromeLanguageModelApi
 */

/** @returns {ChromeLanguageModelApi | null} */
function getLanguageModelApi() {
  if (typeof globalThis === 'undefined') return null;
  const g = /** @type {Record<string, unknown>} */ (globalThis);
  const direct = /** @type {ChromeLanguageModelApi | undefined} */ (g.LanguageModel);
  if (direct && typeof direct.create === 'function') return direct;
  const ai = /** @type {{ languageModel?: ChromeLanguageModelApi } | undefined} */ (g.ai);
  if (ai && ai.languageModel && typeof ai.languageModel.create === 'function') {
    return ai.languageModel;
  }
  return null;
}

/**
 * @param {string | undefined} state
 * @returns {AiAvailability}
 */
function mapAvailabilityState(state) {
  switch (state) {
    case 'available':
    case 'readily':
      return AVAIL_AVAILABLE;
    case 'downloadable':
    case 'after-download':
      return AVAIL_DOWNLOADABLE;
    case 'downloading':
      return AVAIL_DOWNLOADING;
    case 'unavailable':
    case 'no':
      return AVAIL_UNAVAILABLE;
    default:
      return AVAIL_UNAVAILABLE;
  }
}

/**
 * @param {string} raw
 * @param {number} limit
 * @returns {SmartReplySuggestion[]}
 */
function parseReplyLines(raw, limit) {
  const max = Math.min(Math.max(limit || 3, 1), 8);
  /** @type {SmartReplySuggestion[]} */
  const out = [];
  /** @type {Set<string>} */
  const seen = new Set();

  for (const line of String(raw || '').split(/\r?\n/)) {
    if (out.length >= max) break;
    let cleaned = line
      .trim()
      .replace(/^[-*•>]+\s*/, '')
      .replace(/^\d{1,2}[.):-]\s*/, '')
      .trim();
    if (
      cleaned.length >= 2 &&
      ((cleaned.startsWith('"') && cleaned.endsWith('"')) ||
        (cleaned.startsWith("'") && cleaned.endsWith("'")))
    ) {
      cleaned = cleaned.slice(1, -1).trim();
    }
    cleaned = cleaned.replace(/\s+/g, ' ');
    if (!cleaned || cleaned.length > 80) continue;
    const key = cleaned.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    out.push({ text: cleaned, confidence: null });
  }
  return out;
}

/** @implements {HybridAiHost} */
export class WebAiHost {
  /**
   * @param {unknown} _events
   * @param {HybridHostRuntime} rt
   */
  constructor(_events, rt) {
    this.rt = rt;
    /** @type {AiAvailability} */
    this.cachedAvailability = AVAIL_UNAVAILABLE;
    this.refreshAvailability();
  }

  refreshAvailability() {
    const api = getLanguageModelApi();
    if (!api) {
      this.cachedAvailability = AVAIL_UNAVAILABLE;
      return Promise.resolve(this.cachedAvailability);
    }
    if (typeof api.availability === 'function') {
      return api
        .availability()
        .then((state) => {
          this.cachedAvailability = mapAvailabilityState(state);
          return this.cachedAvailability;
        })
        .catch(() => {
          this.cachedAvailability = AVAIL_UNAVAILABLE;
          return this.cachedAvailability;
        });
    } else if (typeof api.capabilities === 'function') {
      return api
        .capabilities()
        .then((caps) => {
          this.cachedAvailability = mapAvailabilityState(caps?.available);
          return this.cachedAvailability;
        })
        .catch(() => {
          this.cachedAvailability = AVAIL_UNAVAILABLE;
          return this.cachedAvailability;
        });
    }
    return Promise.resolve(this.cachedAvailability);
  }

  /** @returns {AiAvailability} */
  availability() {
    if (!getLanguageModelApi()) return AVAIL_UNAVAILABLE;
    return this.cachedAvailability;
  }

  /** @returns {AiCapabilities} */
  capabilities() {
    const present = getLanguageModelApi() !== null;
    return {
      onDevice: true,
      supportsRemote: false,
      supportsTextGeneration: present,
      supportsSmartReply: present,
      supportsStreaming: false,
      backendName: 'web-prompt-api',
    };
  }

  /**
   * @param {AiGenerationRequest} request
   * @returns {Promise<AiGenerationResponse>}
   */
  async generateText(request) {
    if (request.locality === LOCALITY_REMOTE_ONLY) {
      throw this.rt.fail(this.rt.Unsupported, 'Browser Prompt API (LanguageModel) is on-device only');
    }
    const api = getLanguageModelApi();
    if (!api) {
      throw this.rt.fail(this.rt.Unsupported, 'Browser Prompt API (LanguageModel) is unavailable');
    }
    if (typeof api.availability === 'function') {
      const state = await api.availability();
      this.cachedAvailability = mapAvailabilityState(state);
      if (this.cachedAvailability !== AVAIL_AVAILABLE) {
        throw this.rt.fail(this.rt.NotFound, `Browser LanguageModel state is ${state}`);
      }
    }

    /** @type {Record<string, unknown>} */
    const opts = {};
    if (request.systemPrompt) {
      opts.systemPrompt = request.systemPrompt;
    }
    if (typeof request.temperature === 'number' && Number.isFinite(request.temperature)) {
      opts.temperature = request.temperature;
    }

    const session = await api.create(opts);
    try {
      const promptText = (request.messages || [])
        .map((m) => {
          const prefix = m.role === 0 ? 'System' : m.role === 2 ? 'Assistant' : 'User';
          return `${prefix}: ${m.content}`;
        })
        .join('\n');
      const text = await session.prompt(promptText);
      return {
        text: String(text ?? ''),
        model: 'chrome-language-model',
        finishReason: 'stop',
      };
    } finally {
      if (typeof session.destroy === 'function') {
        session.destroy();
      }
    }
  }

  /**
   * @param {SmartReplyRequest} request
   * @returns {Promise<SmartReplySuggestion[]>}
   */
  async suggestReplies(request) {
    const entries = (request.entries || []).filter((e) => e.text && e.text.trim().length > 0);
    if (entries.length === 0) return [];
    const limit = Math.min(Math.max(request.maxSuggestions || 3, 1), 8);
    const tone = request.toneHint && request.toneHint.trim() ? request.toneHint.trim() : 'natural and concise';
    const transcript = entries
      .slice(-10)
      .map((e) => `${e.isSelf ? 'Me' : e.senderName || e.senderId}: ${e.text.trim()}`)
      .join('\n');

    const resp = await this.generateText({
      systemPrompt: `Suggest ${limit} short ready-to-send replies for "Me", one per line, no numbering or quotes, ${tone} tone.`,
      messages: [{ role: 1, content: `Conversation:\n${transcript}\n\nSuggested replies for Me:`, sender: null, timestampMs: null }],
      maxTokens: 128,
      temperature: 0.4,
      locality: request.locality ?? null,
    });
    return parseReplyLines(resp.text, limit);
  }
}

export default WebAiHost;
