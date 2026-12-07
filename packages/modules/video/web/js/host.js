// @ts-check
/**
 * Browser implementation of the `Video` hybrid module (`impl = "host"`), bound to Rust by the
 * generated `nativeview_video::export_video_web_host!` glue (ADR-018) and type-checked against
 * `HybridVideoHost` (`web_host_js_typecheck`).
 *
 * One host serves every surface of the page (`[INV:web-multi-surface-isolation]`): sessions belong
 * to the surface that created them (`0n`: none) and cross-surface calls fail `NotFound` before
 * argument validation. `VideoWebSystem` (Rust) renders `<video data-nv-video-session="N">` and
 * dispatches bubbling `nvvideoplayer` events when elements connect; this host owns DOM binding,
 * zero-reload SSR adoption, synchronous `play()` (preserving user activation), lazy
 * `MutationObserver` detach (`allowBackgroundAudio`), and `timeupdate` progress throttling.
 */

import {
  MAX_PLAYBACK_RATE,
  MIN_PLAYBACK_RATE,
  formatPlayError,
  readElementMetrics,
  secondsToMs,
  stripLeadingSpaces,
  validateMediaUri,
} from './media.js';

export { validateMediaUri };

/** @typedef {import('@nativeview/host').HybridHostRuntime} Runtime */
/** @typedef {import('../ts/video_hybrid.generated.js').CreateVideoHost} CreateVideoHost */
/** @typedef {import('../ts/video_hybrid.generated.js').HybridVideoHost} HybridVideoHost */
/** @typedef {import('../ts/video_hybrid.generated.js').HybridVideoEvents} Events */
/** @typedef {import('../ts/video_hybrid.generated.js').VideoCapabilities} VideoCapabilities */
/** @typedef {import('../ts/video_hybrid.generated.js').VideoPlaybackSnapshot} VideoPlaybackSnapshot */
/** @typedef {import('../ts/video_hybrid.generated.js').VideoPlaybackState} VideoPlaybackState */
/** @typedef {import('../ts/video_hybrid.generated.js').VideoPlayerConfig} VideoPlayerConfig */

/** DOM event dispatched by `VideoWebSystem` on `<video>` elements to (re)bind them. */
export const VIDEO_BIND_EVENT = 'nvvideoplayer';
/** DOM attribute naming a `<video>` element's session id (`0` = unbound). */
export const VIDEO_SESSION_ATTR = 'data-nv-video-session';
/** DOM attribute carrying a validated initial URI for a session-less `<video>` element. */
export const VIDEO_INITIAL_SRC_ATTR = 'data-nv-video-initial-src';

const State = /** @type {const} */ ({
  Idle: 0, Loading: 1, Ready: 2, Playing: 3, Paused: 4, Buffering: 5, Ended: 6, Failed: 7,
});

/**
 * @typedef {{
 *   el: HTMLVideoElement,
 *   detachBase: () => void,
 *   detachProgress: () => void,
 *   lastProgressEmitMs: number,
 * }} VideoBinding
 */

/**
 * @typedef {{
 *   id: number,
 *   owner: bigint,
 *   sourceUri: string,
 *   autoplay: boolean,
 *   progressIntervalMs: number,
 *   snapshot: VideoPlaybackSnapshot,
 *   binding: VideoBinding | null,
 *   detached: boolean,
 * }} VideoSession
 */

/** @implements {HybridVideoHost} */
class WebVideoHost {
  /**
   * @param {Events} events
   * @param {Runtime} rt
   */
  constructor(events, rt) {
    this.events = events;
    this.rt = rt;
    this.nextSessionId = 1;
    /** @type {Map<number, VideoSession>} */
    this.sessions = new Map();
    /** @type {Map<HTMLVideoElement, number>} */
    this.elToSession = new Map();
    /** @type {Set<HTMLVideoElement>} */
    this.boundElements = new Set();
    /** @type {WeakMap<HTMLVideoElement, string>} */
    this.initialWritten = new WeakMap();
    /** @type {WeakSet<HTMLVideoElement>} */
    this.sessionTouched = new WeakSet();
    /** @type {MutationObserver | null} */
    this.observer = null;
    this.noSession = rt.fail(rt.NotFound, 'no such video session');
    this.invalidArg = rt.fail(rt.InvalidArg, 'invalid video argument');
    this.doc = typeof document !== 'undefined' ? document : null;
    /** @param {Event} e */
    this.onBindEvent = (e) => {
      if (typeof HTMLVideoElement !== 'undefined' && e.target instanceof HTMLVideoElement) {
        this.bindElement(e.target);
      }
    };
    this.doc?.addEventListener(VIDEO_BIND_EVENT, this.onBindEvent, true);
  }

  /**
   * @param {bigint} surface
   * @param {number} sessionId
   * @returns {VideoSession}
   */
  owned(surface, sessionId) {
    return this.rt.ownedSession(this.sessions, surface, sessionId, this.noSession);
  }

  /** @param {number} volume */
  validateVolume(volume) {
    if (!Number.isFinite(volume)) throw this.invalidArg;
    return Math.min(1, Math.max(0, volume));
  }

  /** @param {number} rate */
  validateRate(rate) {
    if (!Number.isFinite(rate) || rate <= 0) throw this.invalidArg;
    return Math.min(MAX_PLAYBACK_RATE, Math.max(MIN_PLAYBACK_RATE, rate));
  }

  /**
   * @param {VideoSession} s
   * @param {VideoPlaybackState} state
   */
  markState(s, state) {
    if (s.snapshot.state === state) return;
    s.snapshot.state = state;
    if (s.owner !== 0n) this.events.stateChanged(s.owner, s.id, state);
  }

  /**
   * @param {VideoSession} s
   * @param {bigint} durMs
   * @param {number} width
   * @param {number} height
   */
  recordReady(s, durMs, width, height) {
    if (this.sessions.get(s.id) !== s) return;
    s.snapshot.durationMs = durMs;
    s.snapshot.videoWidth = width;
    s.snapshot.videoHeight = height;
    const promote = s.snapshot.state === State.Loading || s.snapshot.state === State.Idle;
    if (promote) s.snapshot.state = State.Ready;
    if (s.owner !== 0n) {
      this.events.ready(s.owner, s.id, durMs, width, height);
      if (promote) this.events.stateChanged(s.owner, s.id, State.Ready);
    }
  }

  /**
   * @param {VideoSession} s
   * @param {number} code
   * @param {string} message
   */
  recordError(s, code, message) {
    if (this.sessions.get(s.id) !== s) return;
    s.snapshot.state = State.Failed;
    if (s.owner !== 0n) {
      this.events.error(s.owner, s.id, code, message);
      this.events.stateChanged(s.owner, s.id, State.Failed);
    }
  }

  /**
   * Synchronously calls `el.play()` inside the Direct-FFI call to preserve browser user activation.
   * @param {VideoSession} s
   * @param {HTMLVideoElement} el
   */
  callPlaySync(s, el) {
    try {
      const promise = el.play();
      if (promise && typeof promise.then === 'function') {
        promise.then(
          () => {},
          (err) => {
            const { name, message } = formatPlayError(err);
            if (name !== 'AbortError') this.recordError(s, -1, message);
          },
        );
      }
    } catch {
      this.markState(s, State.Paused);
    }
  }

  /**
   * @param {VideoSession} s
   * @param {VideoBinding} binding
   */
  syncProgressListener(s, binding) {
    binding.detachProgress();
    if (s.progressIntervalMs <= 0) return;
    const minGap = s.progressIntervalMs;
    const onTimeUpdate = () => {
      if (this.sessions.get(s.id) !== s) return;
      const now = Date.now();
      if (now - binding.lastProgressEmitMs < minGap) return;
      binding.lastProgressEmitMs = now;
      const m = readElementMetrics(binding.el);
      s.snapshot.positionMs = m.posMs;
      s.snapshot.durationMs = m.durMs;
      s.snapshot.bufferedMs = m.bufMs;
      if (s.progressIntervalMs > 0 && s.owner !== 0n) {
        this.events.progress(s.owner, s.id, m.posMs, m.durMs, m.bufMs);
      }
    };
    binding.el.addEventListener('timeupdate', onTimeUpdate);
    binding.detachProgress = () => {
      binding.el.removeEventListener('timeupdate', onTimeUpdate);
      binding.detachProgress = () => {};
    };
  }

  /**
   * @param {VideoSession} s
   * @param {HTMLVideoElement} el
   * @returns {VideoBinding}
   */
  attachListeners(s, el) {
    const onLoadedMetadata = () => {
      const m = readElementMetrics(el);
      this.recordReady(s, m.durMs, m.width, m.height);
    };
    const onPlaying = () => {
      if (this.sessions.get(s.id) === s) this.markState(s, State.Playing);
    };
    const onPause = () => {
      if (this.sessions.get(s.id) === s) this.markState(s, State.Paused);
    };
    const onWaiting = () => {
      if (this.sessions.get(s.id) === s) this.markState(s, State.Buffering);
    };
    const onEnded = () => {
      if (this.sessions.get(s.id) !== s) return;
      const changed = !s.snapshot.looping && s.snapshot.state !== State.Ended;
      if (changed) s.snapshot.state = State.Ended;
      if (s.owner !== 0n) {
        this.events.ended(s.owner, s.id);
        if (changed) this.events.stateChanged(s.owner, s.id, State.Ended);
      }
    };
    const onError = () => {
      const err = el.error;
      const code = err ? err.code : -1;
      const msg = err
        ? (err.message || `HTMLMediaElement error code ${code}`)
        : 'Video playback error';
      this.recordError(s, code, msg);
    };
    /** @type {Array<[string, () => void]>} */
    const pairs = [
      ['loadedmetadata', onLoadedMetadata],
      ['playing', onPlaying],
      ['pause', onPause],
      ['waiting', onWaiting],
      ['ended', onEnded],
      ['error', onError],
    ];
    for (const [ev, fn] of pairs) el.addEventListener(ev, fn);
    /** @type {VideoBinding} */
    const binding = {
      el,
      detachBase: () => {
        for (const [ev, fn] of pairs) el.removeEventListener(ev, fn);
      },
      detachProgress: () => {},
      lastProgressEmitMs: 0,
    };
    this.syncProgressListener(s, binding);
    return binding;
  }

  /**
   * Releases a session's bound `<video>` element and pauses it unconditionally.
   * @param {VideoSession} s
   */
  teardownBinding(s) {
    const b = s.binding;
    if (!b) return;
    s.binding = null;
    s.detached = false;
    b.detachProgress();
    b.detachBase();
    this.initialWritten.delete(b.el);
    if (this.elToSession.get(b.el) === s.id) this.elToSession.delete(b.el);
    this.boundElements.delete(b.el);
    try {
      b.el.pause();
    } catch {
      // ignore detached element errors
    }
    this.syncObserver();
  }

  /**
   * Handles a `<video>` element being removed from the document or switched to another session.
   * @param {HTMLVideoElement} el
   */
  handleElementDetached(el) {
    const sid = this.elToSession.get(el);
    this.elToSession.delete(el);
    this.boundElements.delete(el);
    this.initialWritten.delete(el);
    if (sid !== undefined) {
      const s = this.sessions.get(sid);
      if (s?.binding?.el === el) {
        s.snapshot.positionMs = secondsToMs(el.currentTime);
        if (s.snapshot.allowBackgroundAudio) {
          // Keep binding & listeners alive so pause()/closeSession()/teardown still stop it.
          s.detached = true;
        } else {
          s.binding.detachProgress();
          s.binding.detachBase();
          s.binding = null;
          s.detached = false;
          try {
            el.pause();
          } catch {
            // ignore
          }
          if (s.snapshot.state === State.Playing) this.markState(s, State.Paused);
        }
      }
    }
    this.syncObserver();
  }

  syncObserver() {
    if (this.boundElements.size > 0 && !this.observer && this.doc && typeof MutationObserver !== 'undefined') {
      this.observer = new MutationObserver(() => {
        for (const el of [...this.boundElements]) {
          if (!el.isConnected) this.handleElementDetached(el);
        }
      });
      this.observer.observe(this.doc, { childList: true, subtree: true });
    } else if (this.boundElements.size === 0 && this.observer) {
      this.observer.disconnect();
      this.observer = null;
    }
  }

  /**
   * Binds `el` to the session named by `data-nv-video-session`.
   * @param {HTMLVideoElement} el
   */
  bindElement(el) {
    const sid = Number(el.getAttribute(VIDEO_SESSION_ATTR)) || 0;
    const prevSid = this.elToSession.get(el);
    if (prevSid !== undefined && prevSid !== sid) {
      this.handleElementDetached(el);
    }
    if (sid === 0) {
      const initialSrc = el.getAttribute(VIDEO_INITIAL_SRC_ATTR);
      const valid = initialSrc ? validateMediaUri(initialSrc, this.rt.utf8ByteLen) : null;
      if (valid !== null) {
        this.sessionTouched.delete(el);
        const prev = this.initialWritten.get(el) ?? null;
        const existingSrc = el.getAttribute('src');
        const current = prev ?? (existingSrc !== null ? stripLeadingSpaces(existingSrc) : null);
        if (current !== valid) el.src = valid;
        this.initialWritten.set(el, valid);
      } else {
        const hadInitial = this.initialWritten.delete(el);
        const hadSession = this.sessionTouched.delete(el);
        if (prevSid !== undefined || hadInitial || hadSession) {
          if (el.getAttribute('src') !== null) {
            el.removeAttribute('src');
            el.load();
          }
        }
      }
      return;
    }
    this.initialWritten.delete(el);
    const s = this.sessions.get(sid);
    if (!s) return;

    let resumedPosMs = s.snapshot.positionMs;
    if (s.binding) {
      if (s.binding.el === el) {
        s.detached = false;
        this.elToSession.set(el, sid);
        this.boundElements.add(el);
        this.syncObserver();
        return;
      }
      if (!s.detached && s.binding.el.isConnected) {
        // Strict 1-to-1 mount lock: refuse to steal a session mounted on another connected element.
        return;
      }
      // Re-attaching after background-audio detach or stale disconnected element.
      const prevPos = secondsToMs(s.binding.el.currentTime);
      if (prevPos > 0n) resumedPosMs = prevPos;
      this.teardownBinding(s);
    }

    // Zero-reload SSR hydration: adopt matching `src` without reassigning `el.src`.
    let synthesizeReady = false;
    if (s.sourceUri.length > 0) {
      const existingSrc = el.getAttribute('src');
      if (existingSrc !== null && stripLeadingSpaces(existingSrc) === s.sourceUri) {
        synthesizeReady = el.readyState >= 1;
      } else {
        el.src = s.sourceUri;
      }
    }

    el.muted = s.snapshot.muted;
    el.loop = s.snapshot.looping;
    el.volume = s.snapshot.volume;
    el.playbackRate = s.snapshot.playbackRate;
    if (resumedPosMs > 0n) el.currentTime = Number(resumedPosMs) / 1000;

    s.binding = this.attachListeners(s, el);
    s.detached = false;
    this.elToSession.set(el, sid);
    this.boundElements.add(el);
    this.sessionTouched.add(el);
    this.syncObserver();

    if (synthesizeReady) {
      const m = readElementMetrics(el);
      this.recordReady(s, m.durMs, m.width, m.height);
    }
    if (s.snapshot.state === State.Playing) {
      this.callPlaySync(s, el);
    }
  }

  /** @param {number} sid */
  adoptUnbound(sid) {
    if (!this.doc || typeof HTMLVideoElement === 'undefined') return;
    const el = this.doc.querySelector(`video[${VIDEO_SESSION_ATTR}="${sid}"]`);
    if (el instanceof HTMLVideoElement && el.isConnected) this.bindElement(el);
  }

  /** @param {bigint} _surface @returns {VideoCapabilities} */
  capabilities(_surface) {
    return {
      supported: true, supportsHardwareDecode: true, supportsExternalTexture: false,
      supportsRateControl: true, supportsPip: false, reserved0: 0, reserved1: 0, reserved2: 0,
    };
  }

  /** @param {bigint} surface @param {VideoPlayerConfig} config */
  createSession(surface, config) {
    let sourceUri = '';
    if (config.sourceUri.length > 0) {
      const valid = validateMediaUri(config.sourceUri, this.rt.utf8ByteLen);
      if (valid === null) throw this.invalidArg;
      sourceUri = valid;
    }
    const volume = this.validateVolume(config.volume);
    const playbackRate = this.validateRate(config.playbackRate === 0 ? 1 : config.playbackRate);
    const state = sourceUri.length === 0
      ? State.Idle
      : config.autoplay
        ? State.Playing
        : State.Loading;

    let id = this.nextSessionId;
    while (id === 0 || this.sessions.has(id)) {
      id = (id % 0xffff_ffff) + 1;
    }
    this.nextSessionId = (id % 0xffff_ffff) + 1;

    /** @type {VideoSession} */
    const session = {
      id,
      owner: surface,
      sourceUri,
      autoplay: config.autoplay,
      progressIntervalMs: config.progressIntervalMs >>> 0,
      snapshot: {
        positionMs: 0n,
        durationMs: 0n,
        bufferedMs: 0n,
        volume,
        playbackRate,
        videoWidth: 0,
        videoHeight: 0,
        state,
        muted: config.muted,
        looping: config.looping,
        allowBackgroundAudio: config.allowBackgroundAudio,
        reserved: 0,
      },
      binding: null,
      detached: false,
    };
    this.sessions.set(id, session);
    if (state !== State.Idle && surface !== 0n) {
      this.events.stateChanged(surface, id, state);
    }
    this.adoptUnbound(id);
    return id;
  }

  /** @param {bigint} surface @param {number} sessionId */
  closeSession(surface, sessionId) {
    const s = this.owned(surface, sessionId);
    this.sessions.delete(sessionId);
    this.teardownBinding(s);
  }

  /** @param {bigint} surface @param {number} sessionId @param {string} uri */
  setSource(surface, sessionId, uri) {
    const s = this.owned(surface, sessionId);
    const valid = validateMediaUri(uri, this.rt.utf8ByteLen);
    if (valid === null) throw this.invalidArg;
    s.sourceUri = valid;
    s.snapshot.positionMs = 0n;
    s.snapshot.durationMs = 0n;
    s.snapshot.bufferedMs = 0n;
    s.snapshot.videoWidth = 0;
    s.snapshot.videoHeight = 0;
    const nextState = s.autoplay ? State.Playing : State.Loading;
    s.snapshot.state = nextState;
    if (s.owner !== 0n) this.events.stateChanged(s.owner, s.id, nextState);
    if (s.binding) {
      s.binding.el.src = valid;
      s.binding.el.load();
      if (s.autoplay) this.callPlaySync(s, s.binding.el);
    }
  }

  /** @param {bigint} surface @param {number} sessionId */
  play(surface, sessionId) {
    const s = this.owned(surface, sessionId);
    this.markState(s, State.Playing);
    if (s.binding) this.callPlaySync(s, s.binding.el);
  }

  /** @param {bigint} surface @param {number} sessionId */
  pause(surface, sessionId) {
    const s = this.owned(surface, sessionId);
    if (s.binding) {
      s.binding.el.pause();
      s.snapshot.positionMs = secondsToMs(s.binding.el.currentTime);
    }
    this.markState(s, State.Paused);
  }

  /** @param {bigint} surface @param {number} sessionId @param {bigint} positionMs */
  seekMs(surface, sessionId, positionMs) {
    const s = this.owned(surface, sessionId);
    const clamped = s.snapshot.durationMs > 0n && positionMs > s.snapshot.durationMs
      ? s.snapshot.durationMs
      : positionMs;
    s.snapshot.positionMs = clamped;
    if (s.binding) s.binding.el.currentTime = Number(clamped) / 1000;
  }

  /** @param {bigint} surface @param {number} sessionId @param {number} volume */
  setVolume(surface, sessionId, volume) {
    const s = this.owned(surface, sessionId);
    const v = this.validateVolume(volume);
    s.snapshot.volume = v;
    if (s.binding) s.binding.el.volume = v;
  }

  /** @param {bigint} surface @param {number} sessionId @param {boolean} muted */
  setMuted(surface, sessionId, muted) {
    const s = this.owned(surface, sessionId);
    s.snapshot.muted = muted;
    if (s.binding) s.binding.el.muted = muted;
  }

  /** @param {bigint} surface @param {number} sessionId @param {boolean} looping */
  setLooping(surface, sessionId, looping) {
    const s = this.owned(surface, sessionId);
    s.snapshot.looping = looping;
    if (s.binding) s.binding.el.loop = looping;
  }

  /** @param {bigint} surface @param {number} sessionId @param {number} rate */
  setPlaybackRate(surface, sessionId, rate) {
    const s = this.owned(surface, sessionId);
    const r = this.validateRate(rate);
    s.snapshot.playbackRate = r;
    if (s.binding) s.binding.el.playbackRate = r;
  }

  /** @param {bigint} surface @param {number} sessionId @param {boolean} allow */
  setAllowBackgroundAudio(surface, sessionId, allow) {
    const s = this.owned(surface, sessionId);
    s.snapshot.allowBackgroundAudio = allow;
    if (!allow && s.detached && s.binding) {
      s.snapshot.positionMs = secondsToMs(s.binding.el.currentTime);
      this.teardownBinding(s);
      if (s.snapshot.state === State.Playing) this.markState(s, State.Paused);
    }
  }

  /** @param {bigint} surface @param {number} sessionId @param {number} intervalMs */
  setProgressIntervalMs(surface, sessionId, intervalMs) {
    const s = this.owned(surface, sessionId);
    s.progressIntervalMs = intervalMs >>> 0;
    if (s.binding) this.syncProgressListener(s, s.binding);
  }

  /**
   * @param {bigint} surface
   * @param {number} sessionId
   * @returns {VideoPlaybackSnapshot}
   */
  playbackState(surface, sessionId) {
    const s = this.owned(surface, sessionId);
    if (s.binding) {
      const m = readElementMetrics(s.binding.el);
      s.snapshot.positionMs = m.posMs;
      s.snapshot.durationMs = m.durMs;
      s.snapshot.bufferedMs = m.bufMs;
      s.snapshot.videoWidth = m.width;
      s.snapshot.videoHeight = m.height;
    }
    return { ...s.snapshot };
  }

  /** @param {bigint} surface */
  onSurfaceTeardown(surface) {
    if (surface === 0n) return;
    for (const s of [...this.sessions.values()]) {
      if (s.owner === surface) {
        this.sessions.delete(s.id);
        this.teardownBinding(s);
      }
    }
  }

  dispose() {
    this.doc?.removeEventListener(VIDEO_BIND_EVENT, this.onBindEvent, true);
    for (const s of [...this.sessions.values()]) {
      this.sessions.delete(s.id);
      this.teardownBinding(s);
    }
    this.boundElements.clear();
    this.elToSession.clear();
    this.syncObserver();
  }
}

/** @type {CreateVideoHost} */
export const createVideoHost = (events, rt) => new WebVideoHost(events, rt);
