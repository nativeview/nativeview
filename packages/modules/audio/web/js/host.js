// @ts-check
/** @typedef {import('../ts/audio_hybrid.generated.js').RemoteCommand} RemoteCommand */
/** @typedef {import('../ts/audio_hybrid.generated.js').PlaybackState} PlaybackState */
/** @typedef {import('../ts/audio_hybrid.generated.js').SpeechStatus} SpeechStatus */
/** @typedef {{ buffer: AudioBuffer, durationMs: number, positionMs: number, rate: number, volume: number, looping: boolean, state: PlaybackState, source: AudioBufferSourceNode | null, gain: GainNode | null, startedAt: number, startOffsetMs: number }} ClipRecord */
/** @typedef {{ stream: MediaStream, rec: MediaRecorder, chunks: Blob[], timer: ReturnType<typeof setInterval>, startedAt: number, sampleRate: number, channels: number }} CaptureRecord */

const STATE = /** @type {const} */ ({ Idle: 0, Playing: 1, Paused: 2, Stopped: 3, Ended: 4 });
const CMD = /** @type {const} */ ({ Play: 0, Pause: 1, Stop: 3, NextTrack: 4, PreviousTrack: 5, SeekForward: 6, SeekBackward: 7, SeekTo: 8 });

/** @param {Uint8Array} wav */
function parseWavPcm(wav) {
  if (wav.byteLength < 44) return null;
  const view = new DataView(wav.buffer, wav.byteOffset, wav.byteLength);
  if (view.getUint32(0, false) !== 0x52494646 || view.getUint32(8, false) !== 0x57415645) return null;
  let pos = 12, tag = 0, ch = 0, sr = 0, bits = 0, dataOff = -1, dataLen = 0;
  while (pos + 8 <= wav.byteLength) {
    const id = view.getUint32(pos, false), len = view.getUint32(pos + 4, true), start = pos + 8;
    if (start + len > wav.byteLength) return null;
    if (id === 0x666d7420 && len >= 16) {
      tag = view.getUint16(start, true); ch = view.getUint16(start + 2, true);
      sr = view.getUint32(start + 4, true); bits = view.getUint16(start + 14, true);
    } else if (id === 0x64617461) { dataOff = start; dataLen = len; }
    if (tag && dataOff >= 0) break;
    pos = start + len + (len & 1);
  }
  if (dataOff < 0 || !ch || !sr || !((tag === 1 && bits === 16) || (tag === 3 && bits === 32))) return null;
  return { tag, ch, sr, bits, dataOff, frames: Math.floor(dataLen / (ch * (bits / 8))) };
}

/** @param {MediaStream | null | undefined} stream */
function stopTracks(stream) {
  stream?.getTracks?.().forEach((/** @type {MediaStreamTrack} */ t) => { try { t.stop(); } catch {} });
}

/** @type {import('../ts/audio_hybrid.generated.js').CreateAudioHost} */
export const createAudioHost = (events, rt) => {
  const g = /** @type {any} */ (globalThis);
  const AudioCtx = g.AudioContext || g.webkitAudioContext;
  const SpeechCtor = g.SpeechRecognition || g.webkitSpeechRecognition;
  const mediaSession = g.navigator?.mediaSession;
  const mediaDevices = g.navigator?.mediaDevices;
  const MediaRec = g.MediaRecorder;
  /** @type {AudioContext | undefined} */ let ctx;
  /** @type {Map<number, ClipRecord>} */ const clips = new Map();
  let nextId = 1;
  /** @type {CaptureRecord | null} */ let capture = null;
  /** @type {any} */ let recognition = null;

  /** @returns {AudioContext} */
  const ensureCtx = () => { if (!AudioCtx) throw rt.fail(rt.Unsupported, 'Web Audio unavailable'); if (!ctx) ctx = new AudioCtx(); return /** @type {AudioContext} */ (ctx); };
  /** @param {number} r */ const validRate = (r) => Number.isFinite(r) && r >= 0.25 && r <= 4.0;
  /** @param {number} v */ const validVol = (v) => Number.isFinite(v) && v >= 0.0 && v <= 1.0;

  if (mediaSession?.setActionHandler) {
    /** @type {[string, RemoteCommand][]} */
    const map = [['play', CMD.Play], ['pause', CMD.Pause], ['stop', CMD.Stop], ['nexttrack', CMD.NextTrack],
      ['previoustrack', CMD.PreviousTrack], ['seekforward', CMD.SeekForward], ['seekbackward', CMD.SeekBackward], ['seekto', CMD.SeekTo]];
    for (const [action, command] of map) {
      try {
        mediaSession.setActionHandler(action, (/** @type {any} */ d) => {
          const hasPos = typeof d?.seekTime === 'number' && Number.isFinite(d.seekTime);
          events.remoteCommand({ positionMs: hasPos ? Math.max(0, Math.round(d.seekTime * 1000)) : 0, command, hasPosition: hasPos, reserved: 0 });
        });
      } catch {}
    }
  }

  /** @param {ClipRecord} clip */
  function currentPosMs(clip) {
    if (clip.state !== STATE.Playing || !ctx) return clip.positionMs;
    const pos = Math.round(clip.startOffsetMs + Math.max(0, (ctx.currentTime - clip.startedAt) * clip.rate * 1000));
    return clip.durationMs > 0 ? (clip.looping ? pos % clip.durationMs : Math.min(pos, clip.durationMs)) : pos;
  }

  /** @param {ClipRecord} clip @param {number} offsetMs */
  function startSource(clip, offsetMs) {
    const ac = ensureCtx();
    if (ac.state === 'suspended' || /** @type {string} */ (ac.state) === 'interrupted') {
      void ac.resume?.()?.catch?.(() => {});
    }
    if (clip.source) { try { clip.source.onended = null; clip.source.stop(); } catch {} clip.source = null; }
    const src = ac.createBufferSource(), gain = ac.createGain();
    src.buffer = clip.buffer; src.loop = clip.looping; src.playbackRate.value = clip.rate; gain.gain.value = clip.volume;
    src.connect(gain); gain.connect(ac.destination);
    src.onended = () => { if (clip.source === src && !clip.looping) { clip.positionMs = clip.durationMs; clip.state = STATE.Ended; clip.source = null; } };
    clip.source = src; clip.gain = gain; clip.startOffsetMs = offsetMs; clip.startedAt = ac.currentTime; clip.state = STATE.Playing;
    src.start(0, Math.max(0, offsetMs / 1000));
  }

  return {
    capabilities: () => ({ playback: !!AudioCtx, rateControl: !!AudioCtx, nowPlaying: !!mediaSession,
      micCapture: !!(mediaDevices?.getUserMedia && MediaRec), speechToText: !!SpeechCtor }),
    loadClip(data, format) {
      const bytes = data instanceof Uint8Array ? data : new Uint8Array(data);
      if (!bytes.byteLength) throw rt.fail(rt.InvalidArg, 'empty clip');
      const ac = ensureCtx();
      /** @type {AudioBuffer} */ let buf;
      const wav = (format === 2 || format === 7) ? parseWavPcm(bytes) : null;
      if (wav) {
        buf = ac.createBuffer(wav.ch, Math.max(1, wav.frames), wav.sr);
        const view = new DataView(bytes.buffer, bytes.byteOffset + wav.dataOff);
        for (let c = 0; c < wav.ch; c++) {
          const dst = buf.getChannelData(c);
          for (let i = 0; i < wav.frames; i++) {
            const idx = (i * wav.ch + c) * (wav.bits / 8);
            dst[i] = wav.bits === 16 ? view.getInt16(idx, true) / 32768 : view.getFloat32(idx, true);
          }
        }
      } else if (format === 1 || format === 0) {
        const bps = format === 1 ? 2 : 4;
        if (bytes.byteLength % bps !== 0) throw rt.fail(rt.Codec, 'misaligned PCM');
        const frames = bytes.byteLength / bps;
        buf = ac.createBuffer(1, Math.max(1, frames), 48000);
        const dst = buf.getChannelData(0), view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
        for (let i = 0; i < frames; i++) dst[i] = format === 1 ? view.getInt16(i * 2, true) / 32768 : view.getFloat32(i * 4, true);
      } else { throw rt.fail(rt.Codec, 'use WAV or PCM for synchronous clip loading'); }
      const id = nextId++;
      clips.set(id, { buffer: buf, durationMs: Math.round((buf.length / buf.sampleRate) * 1000), positionMs: 0, rate: 1, volume: 1, looping: false, state: STATE.Idle, source: null, gain: null, startedAt: 0, startOffsetMs: 0 });
      return id;
    },
    unloadClip(clipId) {
      const c = clips.get(clipId); if (!c) throw rt.fail(rt.NotFound, 'clip not found');
      if (c.source) { try { c.source.stop(); } catch {} } clips.delete(clipId);
    },
    play(clipId, volume, rate, looping) {
      if (!validVol(volume) || !validRate(rate)) throw rt.fail(rt.InvalidArg, 'invalid gain/rate');
      const c = clips.get(clipId); if (!c) throw rt.fail(rt.NotFound, 'clip not found');
      c.volume = volume; c.rate = rate; c.looping = looping; startSource(c, c.state === STATE.Ended ? 0 : c.positionMs);
    },
    pause(clipId) {
      const c = clips.get(clipId); if (!c) throw rt.fail(rt.NotFound, 'clip not found');
      if (c.state === STATE.Playing) { c.positionMs = currentPosMs(c); try { c.source?.stop(); } catch {} c.source = null; c.state = STATE.Paused; }
    },
    stop(clipId) {
      const c = clips.get(clipId); if (!c) throw rt.fail(rt.NotFound, 'clip not found');
      try { c.source?.stop(); } catch {} c.source = null; c.positionMs = 0; c.state = STATE.Stopped;
    },
    seek(clipId, positionMs) {
      const c = clips.get(clipId); if (!c) throw rt.fail(rt.NotFound, 'clip not found');
      c.positionMs = c.durationMs > 0 ? Math.min(positionMs, c.durationMs) : positionMs;
      if (c.state === STATE.Playing) startSource(c, c.positionMs);
    },
    setRate(clipId, rate) {
      if (!validRate(rate)) throw rt.fail(rt.InvalidArg, 'invalid rate');
      const c = clips.get(clipId); if (!c) throw rt.fail(rt.NotFound, 'clip not found');
      if (c.state === STATE.Playing) { c.startOffsetMs = currentPosMs(c); c.startedAt = ensureCtx().currentTime; if (c.source) c.source.playbackRate.value = rate; }
      c.rate = rate;
    },
    setVolume(clipId, volume) {
      if (!validVol(volume)) throw rt.fail(rt.InvalidArg, 'invalid volume');
      const c = clips.get(clipId); if (!c) throw rt.fail(rt.NotFound, 'clip not found');
      c.volume = volume; if (c.gain) c.gain.gain.value = volume;
    },
    playbackStatus(clipId) {
      const c = clips.get(clipId); if (!c) throw rt.fail(rt.NotFound, 'clip not found');
      return { clipId, positionMs: currentPosMs(c), durationMs: c.durationMs, rate: c.rate, volume: c.volume, state: c.state, looping: c.looping, reserved: 0 };
    },
    setNowPlaying(m) {
      if (!mediaSession) throw rt.fail(rt.Unsupported, 'MediaSession unavailable');
      if (!m.title?.trim()) throw rt.fail(rt.InvalidArg, 'empty title');
      if (typeof g.MediaMetadata === 'function') mediaSession.metadata = new g.MediaMetadata({ title: m.title, artist: m.artist, album: m.album, artwork: m.artworkUrl ? [{ src: m.artworkUrl }] : [] });
      mediaSession.playbackState = m.playing ? 'playing' : 'paused';
      if (mediaSession.setPositionState && m.durationMs > 0) mediaSession.setPositionState({ duration: m.durationMs / 1000, playbackRate: Math.max(0.25, m.rate || 1), position: Math.min(m.durationMs, m.elapsedMs) / 1000 });
    },
    clearNowPlaying() {
      if (!mediaSession) throw rt.fail(rt.Unsupported, 'MediaSession unavailable');
      mediaSession.metadata = null; mediaSession.playbackState = 'none';
    },
    async startCapture(config) {
      if (!mediaDevices?.getUserMedia || !MediaRec) throw rt.fail(rt.Unsupported, 'MediaRecorder unavailable');
      if (capture || config.channels < 1 || config.channels > 2) throw rt.fail(rt.InvalidArg, 'invalid capture');
      const stream = await mediaDevices.getUserMedia({ audio: { channelCount: config.channels, sampleRate: config.sampleRate || undefined } });
      /** @type {ReturnType<typeof setInterval> | undefined} */ let timer;
      try {
        const ac = ensureCtx(), src = ac.createMediaStreamSource(stream), analyser = ac.createAnalyser();
        analyser.fftSize = 1024; src.connect(analyser);
        /** @type {Blob[]} */ const chunks = [];
        const rec = new MediaRec(stream);
        rec.ondataavailable = (/** @type {BlobEvent} */ e) => { if (e.data?.size > 0) chunks.push(e.data); };
        rec.start();
        const startedAt = Date.now(), samples = new Float32Array(analyser.fftSize);
        timer = setInterval(() => {
          analyser.getFloatTimeDomainData(samples);
          let sumSq = 0, peak = 0, clipped = false;
          for (let i = 0; i < samples.length; i++) { const v = samples[i] ?? 0, a = Math.abs(v); if (a >= 0.999) clipped = true; if (a > peak) peak = a; sumSq += v * v; }
          events.captureMeter({ rms: Math.min(1, Math.sqrt(sumSq / samples.length)), peak: Math.min(1, peak), durationMs: Date.now() - startedAt, clipped, reserved0: 0, reserved1: 0 });
        }, Math.max(16, config.meterIntervalMs || 50));
        capture = { stream, rec, chunks, timer, startedAt, sampleRate: ac.sampleRate || 48000, channels: config.channels };
      } catch (err) {
        if (timer !== undefined) clearInterval(timer);
        stopTracks(stream);
        throw rt.fail(rt.IoError, err instanceof Error ? err.message : 'capture setup failed');
      }
    },
    async stopCapture() {
      if (!capture) throw rt.fail(rt.InvalidArg, 'not capturing');
      const cur = capture; capture = null; clearInterval(cur.timer);
      try {
        const data = await new Promise((resolve) => {
          let settled = false;
          const finish = async () => {
            if (settled) return; settled = true; clearTimeout(guard);
            const blob = new Blob(cur.chunks, { type: cur.rec.mimeType || 'audio/webm;codecs=opus' });
            resolve(new Uint8Array(await blob.arrayBuffer()));
          };
          const guard = setTimeout(() => { void finish(); }, g.__nvStopCaptureTimeoutMs ?? 1500);
          cur.rec.onstop = () => { void finish(); };
          try { cur.rec.stop(); } catch { void finish(); }
        });
        return { format: 5, sampleRate: cur.sampleRate, channels: cur.channels, durationMs: Date.now() - cur.startedAt, data };
      } finally { stopTracks(cur.stream); }
    },
    async startSpeech(config) {
      if (!SpeechCtor) throw rt.fail(rt.Unsupported, 'SpeechRecognition unavailable');
      if (recognition) throw rt.fail(rt.InvalidArg, 'speech already active');
      const rec = new SpeechCtor();
      rec.interimResults = !!config.interimResults;
      if (config.locale) rec.lang = config.locale;
      rec.onresult = (/** @type {any} */ ev) => {
        const last = ev.results?.[ev.results.length - 1], alt = last?.[0];
        if (!alt) return;
        events.speechResult({ transcript: alt.transcript ?? '', confidence: alt.confidence ?? 0, isFinal: !!last.isFinal, status: /** @type {SpeechStatus} */ (last.isFinal ? 2 : 1) });
      };
      rec.onerror = (/** @type {any} */ ev) => {
        if (recognition === rec) recognition = null;
        const code = String(ev?.error ?? '');
        const denied = code === 'not-allowed' || code === 'service-not-allowed';
        events.speechResult({ transcript: '', confidence: 0, isFinal: true, status: /** @type {SpeechStatus} */ (denied ? 4 : 3) });
      };
      rec.onend = () => { if (recognition === rec) recognition = null; };
      recognition = rec;
      try { rec.start(); } catch (err) {
        if (recognition === rec) recognition = null;
        throw rt.fail(rt.IoError, err instanceof Error ? err.message : 'speech start failed');
      }
    },
    stopSpeech() { if (recognition) { const r = recognition; recognition = null; try { r.stop(); } catch {} } },
    dispose() {
      for (const c of clips.values()) { try { c.source?.stop(); } catch {} } clips.clear();
      if (capture) { const cur = capture; capture = null; clearInterval(cur.timer); try { cur.rec.stop(); } catch {} stopTracks(cur.stream); }
      if (recognition) { const r = recognition; recognition = null; try { r.stop(); } catch {} }
    },
  };
};
