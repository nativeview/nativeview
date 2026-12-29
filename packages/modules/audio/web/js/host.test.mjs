import test from 'node:test';
import assert from 'node:assert/strict';
import { createAudioHost } from './host.js';

function makeWav(sampleRate, frames) {
  const dataLen = frames * 2;
  const buf = new ArrayBuffer(44 + dataLen);
  const v = new DataView(buf);
  const s = (o, str) => [...str].forEach((c, i) => v.setUint8(o + i, c.charCodeAt(0)));
  s(0, 'RIFF'); v.setUint32(4, 36 + dataLen, true); s(8, 'WAVE');
  s(12, 'fmt '); v.setUint32(16, 16, true); v.setUint16(20, 1, true);
  v.setUint16(22, 1, true); v.setUint32(24, sampleRate, true);
  v.setUint32(28, sampleRate * 2, true); v.setUint16(32, 2, true); v.setUint16(34, 16, true);
  s(36, 'data'); v.setUint32(40, dataLen, true);
  for (let i = 0; i < frames; i++) v.setInt16(44 + i * 2, Math.round(Math.sin(i * 0.1) * 16384), true);
  return new Uint8Array(buf);
}

test('Web Audio playback, 1.5x/2.0x scrubbing, MediaSession, capture RMS, and SpeechRecognition', async () => {
  let nowSec = 0;
  let lastSource = null;
  let lastGain = null;
  const actions = {};
  const remoteEvents = [];
  const meterEvents = [];
  const speechEvents = [];

  globalThis.AudioContext = class {
    get currentTime() { return nowSec; }
    get sampleRate() { return 48000; }
    get destination() { return {}; }
    createBuffer(ch, len, sr) {
      const chans = Array.from({ length: ch }, () => new Float32Array(len));
      return { length: len, sampleRate: sr, getChannelData: (i) => chans[i] };
    }
    createBufferSource() {
      const s = { playbackRate: { value: 1 }, loop: false, buffer: null, connect() {}, start(w, off) { this.offset = off; }, stop() {} };
      lastSource = s; return s;
    }
    createGain() { lastGain = { gain: { value: 1 }, connect() {} }; return lastGain; }
    createMediaStreamSource() { return { connect() {} }; }
    createAnalyser() { return { fftSize: 64, getFloatTimeDomainData(a) { a.fill(0.5); } }; }
  };
  globalThis.MediaMetadata = class { constructor(init) { Object.assign(this, init); } };
  globalThis.MediaRecorder = class {
    constructor() { this.mimeType = 'audio/webm;codecs=opus'; }
    start() { this.ondataavailable?.({ data: new Blob([Uint8Array.of(9, 8, 7)]) }); }
    stop() { this.onstop?.(); }
  };
  let activeSpeech = null;
  globalThis.SpeechRecognition = class {
    start() { activeSpeech = this; }
    stop() {}
  };
  Object.defineProperty(globalThis, 'navigator', {
    configurable: true,
    value: {
      mediaSession: {
        metadata: null, playbackState: 'none', positionState: null,
        setPositionState(p) { this.positionState = p; },
        setActionHandler(name, fn) { actions[name] = fn; },
      },
      mediaDevices: { async getUserMedia() { return { getTracks: () => [{ stop() {} }] }; } },
    },
  });

  const rt = { fail: (c, m) => new Error(`${c}:${m}`), Unsupported: -2, InvalidArg: -4, NotFound: -5, Codec: -7, IoError: -9 };
  const host = createAudioHost({
    remoteCommand: (e) => remoteEvents.push(e),
    captureMeter: (m) => meterEvents.push(m),
    speechResult: (r) => speechEvents.push(r),
  }, rt);

  assert.deepEqual(host.capabilities(), { playback: true, rateControl: true, nowPlaying: true, micCapture: true, speechToText: true });

  const clip = host.loadClip(makeWav(16000, 32000), 2);
  host.play(clip, 0.75, 1.5, false);
  assert.equal(lastSource.playbackRate.value, 1.5);
  assert.equal(lastGain.gain.value, 0.75);
  nowSec = 0.5;
  assert.equal(host.playbackStatus(clip).positionMs, 750);
  host.setRate(clip, 2.0);
  nowSec = 0.75;
  assert.equal(host.playbackStatus(clip).positionMs, 1250);
  host.seek(clip, 1000);
  assert.equal(lastSource.offset, 1);

  host.setNowPlaying({ title: 'Demo', artist: 'NV', album: 'A', artworkUrl: '', durationMs: 2000, elapsedMs: 1000, rate: 2.0, playing: true });
  actions.seekto({ seekTime: 0.4 });
  assert.equal(remoteEvents[0].positionMs, 400);

  await host.startCapture({ sampleRate: 16000, channels: 1, meterIntervalMs: 16 });
  await new Promise((r) => setTimeout(r, 30));
  const captured = await host.stopCapture();
  assert.deepEqual([...captured.data], [9, 8, 7]);
  assert.ok(meterEvents.length >= 1 && Math.abs(meterEvents[0].rms - 0.5) < 0.01);

  await host.startSpeech({ locale: 'en-US', interimResults: true, onDeviceOnly: false });
  activeSpeech.onresult({ results: [[{ transcript: 'hi there', confidence: 0.92 }]] });
  assert.equal(speechEvents[0].transcript, 'hi there');
  host.dispose();
});

test('capture setup error, stuck MediaRecorder stop timeout, and SpeechRecognition error clean up tracks & state', async () => {
  let trackStopped = 0;
  const speechEvents = [];
  globalThis.AudioContext = class {
    get sampleRate() { return 48000; }
    createMediaStreamSource() { return { connect() {} }; }
    createAnalyser() { return { fftSize: 64, getFloatTimeDomainData() {} }; }
  };
  // 1) MediaRecorder throws during setup -> getUserMedia tracks must be stopped immediately.
  globalThis.MediaRecorder = class {
    start() { throw new Error('recorder init failed'); }
  };
  Object.defineProperty(globalThis, 'navigator', {
    configurable: true,
    value: { mediaDevices: { async getUserMedia() { return { getTracks: () => [{ stop() { trackStopped++; } }] }; } } },
  });
  const rt = { fail: (c, m) => new Error(`${c}:${m}`), Unsupported: -2, InvalidArg: -4, IoError: -9 };
  const host = createAudioHost({ remoteCommand() {}, captureMeter() {}, speechResult: (r) => speechEvents.push(r) }, rt);
  await assert.rejects(() => host.startCapture({ sampleRate: 16000, channels: 1, meterIntervalMs: 16 }), /-9:recorder init failed/);
  assert.equal(trackStopped, 1);

  // 2) Stuck MediaRecorder that never fires onstop -> timeout resolves and still stops tracks.
  globalThis.__nvStopCaptureTimeoutMs = 25;
  globalThis.MediaRecorder = class { start() {} stop() { /* intentionally stuck */ } };
  const host2 = createAudioHost({ remoteCommand() {}, captureMeter() {}, speechResult: (r) => speechEvents.push(r) }, rt);
  await host2.startCapture({ sampleRate: 16000, channels: 1, meterIntervalMs: 50 });
  const res = await host2.stopCapture();
  assert.equal(res.data.byteLength, 0);
  assert.equal(trackStopped, 2);
  delete globalThis.__nvStopCaptureTimeoutMs;

  // 3) SpeechRecognition onerror clears active state and reports Denied on not-allowed; start() throw clears state.
  let throwOnStart = true;
  let lastRec = null;
  globalThis.SpeechRecognition = class {
    start() { lastRec = this; if (throwOnStart) throw new Error('mic busy'); }
    stop() {}
  };
  const host3 = createAudioHost({ remoteCommand() {}, captureMeter() {}, speechResult: (r) => speechEvents.push(r) }, rt);
  await assert.rejects(() => host3.startSpeech({ locale: 'en-US', interimResults: false, onDeviceOnly: false }), /-9:mic busy/);
  throwOnStart = false;
  await host3.startSpeech({ locale: 'en-US', interimResults: false, onDeviceOnly: false });
  lastRec.onerror({ error: 'not-allowed' });
  assert.equal(speechEvents.at(-1).status, 4);
  // Active state was cleared so a subsequent startSpeech succeeds cleanly.
  await host3.startSpeech({ locale: 'en-US', interimResults: false, onDeviceOnly: false });
  host3.dispose();
});

test('play resumes suspended and interrupted AudioContext without unhandled rejections', async () => {
  let resumed = 0;
  let state = 'suspended';
  globalThis.AudioContext = class {
    get state() { return state; }
    get currentTime() { return 0; }
    get sampleRate() { return 16000; }
    get destination() { return {}; }
    resume() { resumed++; return Promise.reject(new Error('autoplay blocked')); }
    createBuffer(ch, len, sr) {
      const chans = Array.from({ length: ch }, () => new Float32Array(len));
      return { length: len, sampleRate: sr, getChannelData: (i) => chans[i] };
    }
    createBufferSource() {
      return { playbackRate: { value: 1 }, loop: false, buffer: null, connect() {}, start() {}, stop() {} };
    }
    createGain() { return { gain: { value: 1 }, connect() {} }; }
  };
  Object.defineProperty(globalThis, 'navigator', { configurable: true, value: {} });
  const rt = { fail: (c, m) => new Error(`${c}:${m}`), Unsupported: -2, InvalidArg: -4, NotFound: -5, Codec: -7 };
  const host = createAudioHost({ remoteCommand() {}, captureMeter() {}, speechResult() {} }, rt);
  const clip = host.loadClip(makeWav(16000, 1600), 2);
  host.play(clip, 0.8, 1.0, false);
  await Promise.resolve();
  assert.equal(resumed, 1);
  state = 'interrupted';
  host.play(clip, 0.8, 1.0, false);
  await Promise.resolve();
  assert.equal(resumed, 2);
  host.dispose();
});

test('honest unsupported when browser APIs are absent', async () => {
  delete globalThis.AudioContext;
  delete globalThis.webkitAudioContext;
  delete globalThis.SpeechRecognition;
  delete globalThis.webkitSpeechRecognition;
  Object.defineProperty(globalThis, 'navigator', { configurable: true, value: {} });
  const rt = { fail: (c, m) => new Error(`${c}:${m}`), Unsupported: -2 };
  const host = createAudioHost({ remoteCommand() {}, captureMeter() {}, speechResult() {} }, rt);
  assert.deepEqual(host.capabilities(), { playback: false, rateControl: false, nowPlaying: false, micCapture: false, speechToText: false });
  await assert.rejects(() => host.startSpeech({ locale: '', interimResults: false, onDeviceOnly: false }), /-2/);
});
