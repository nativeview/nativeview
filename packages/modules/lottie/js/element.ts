import { NvLottiePolicy } from '../web/ts/nv_lottie_policy.generated.ts';
import { NvLottieFit, NvLottieLoopMode } from '../ts/nv_lottie_tables.generated.ts';
import type { LottieClient } from '../web/ts/lottie_hybrid.generated.ts';
import {
  NvLottieCanvasPlayer,
  type LottieColorInput,
  type LottieMarker,
  type LottiePlaybackConfigInput,
  type LottieSlotsInput,
} from './player.ts';

export type LottieLoopModeInput = number | 'once' | 'loop' | 'ping-pong' | 'pingpong';
export type LottieFitInput = number | 'contain' | 'cover' | 'fill';

export interface NvLottieCompleteDetail {
  readonly frame: number;
}

const JSON_ASSET_CACHE_MAX = 64;
const jsonAssetCache = new Map<string, Uint8Array>();
let defaultLottieClient: LottieClient | null = null;

/**
 * Registers a default `LottieClient` used by `<nv-lottie>` elements when compiling `json`
 * strings without an explicit per-element `client` property.
 */
export function setDefaultLottieClient(client: LottieClient | null): void {
  defaultLottieClient = client;
}

export function getDefaultLottieClient(): LottieClient | null {
  return defaultLottieClient;
}

export function clearLottieJsonCache(): void {
  jsonAssetCache.clear();
}

export function compileLottieJsonCached(json: string, client: LottieClient): Uint8Array {
  const cached = jsonAssetCache.get(json);
  if (cached) return cached;
  const compiled = client.parseJson(json);
  if (jsonAssetCache.size >= JSON_ASSET_CACHE_MAX) {
    const oldest = jsonAssetCache.keys().next().value;
    if (oldest !== undefined) jsonAssetCache.delete(oldest);
  }
  jsonAssetCache.set(json, compiled);
  return compiled;
}

export function parseLoopModeInput(value: LottieLoopModeInput | null | undefined): number {
  if (typeof value === 'number' && Number.isFinite(value)) return value | 0;
  if (typeof value === 'string') {
    const lower = value.trim().toLowerCase();
    if (lower === 'once' || lower === '0') return NvLottieLoopMode.ONCE;
    if (lower === 'ping-pong' || lower === 'pingpong' || lower === '2') {
      return NvLottieLoopMode.PING_PONG;
    }
  }
  return NvLottieLoopMode.LOOP;
}

export function parseFitInput(value: LottieFitInput | null | undefined): number {
  if (typeof value === 'number' && Number.isFinite(value)) return value | 0;
  if (typeof value === 'string') {
    const lower = value.trim().toLowerCase();
    if (lower === 'cover' || lower === '1') return NvLottieFit.COVER;
    if (lower === 'fill' || lower === '2') return NvLottieFit.FILL;
  }
  return NvLottieFit.CONTAIN;
}

function parseBoolAttr(value: string | null, defaultValue: boolean): boolean {
  if (value === null) return defaultValue;
  const lower = value.trim().toLowerCase();
  if (lower === 'false' || lower === '0' || lower === 'no') return false;
  return true;
}

function parseNumAttr(value: string | null, defaultValue: number): number {
  if (value === null || value.trim() === '') return defaultValue;
  const n = Number(value);
  return Number.isFinite(n) ? n : defaultValue;
}

const BaseHTMLElement: typeof HTMLElement =
  typeof HTMLElement !== 'undefined'
    ? HTMLElement
    : (class {} as unknown as typeof HTMLElement);

/**
 * Light-DOM Custom Element `<nv-lottie>` rendering compiled flat `nv.res.lottie` (`NVLT` v2)
 * assets or JSON strings onto a DPR-scaled `<canvas>` with 0 Hz idle scheduling, property slots,
 * markers, dashes, gradients, track mattes, and RTL mirroring.
 */
export class NvLottieElement extends BaseHTMLElement {
  static readonly observedAttributes: readonly string[] = [
    'playing',
    'loop-mode',
    'fit',
    'speed',
    'progress',
    'start-frame',
    'end-frame',
    'reduced-motion-frame',
    'play-seq',
    'reduced-motion',
    'tint',
    'mirror-directional',
    'inherit-text-color',
    'rtl',
    'marker',
    'json',
  ];

  private canvasEl: HTMLCanvasElement | null = null;
  private player: NvLottieCanvasPlayer | null = null;
  private resizeObserver: ResizeObserver | null = null;

  private _asset: Uint8Array | Uint32Array | null = null;
  private _json: string | null = null;
  private _client: LottieClient | null = null;
  private _playing = true;
  private _loopMode: number = NvLottieLoopMode.LOOP;
  private _fit: number = NvLottieFit.CONTAIN;
  private _speed = 1.0;
  private _progress = -1.0;
  private _startFrame = -1.0;
  private _endFrame = -1.0;
  private _reducedMotionFrame = -1.0;
  private _playSeq = 0;
  private _reducedMotion = false;
  private _tint: LottieColorInput | null = null;
  private _slots: LottieSlotsInput | null = null;
  private _mirrorDirectional = false;
  private _inheritTextColor = false;
  private _rtl = false;
  private _marker: string | null = null;

  get asset(): Uint8Array | Uint32Array | null {
    return this._asset;
  }
  set asset(value: Uint8Array | Uint32Array | null) {
    this._asset = value;
    if (value !== null) this._json = null;
    this.syncAsset();
  }

  get json(): string | null {
    return this._json;
  }
  set json(value: string | null) {
    if (this._json === value && this._asset !== null) return;
    this._json = value;
    this.syncJson();
  }

  get client(): LottieClient | null {
    return this._client;
  }
  set client(value: LottieClient | null) {
    this._client = value;
    if (this._json !== null && this._asset === null) {
      this.syncJson();
    }
  }

  get playing(): boolean {
    return this._playing;
  }
  set playing(value: boolean) {
    this._playing = Boolean(value);
    this.syncConfig();
  }

  get loopMode(): number {
    return this._loopMode;
  }
  set loopMode(value: LottieLoopModeInput) {
    this._loopMode = parseLoopModeInput(value);
    this.syncConfig();
  }

  get fit(): number {
    return this._fit;
  }
  set fit(value: LottieFitInput) {
    this._fit = parseFitInput(value);
    this.syncConfig();
  }

  get speed(): number {
    return this._speed;
  }
  set speed(value: number) {
    this._speed = Number.isFinite(value) ? value : 1.0;
    this.syncConfig();
  }

  get progress(): number {
    return this._progress;
  }
  set progress(value: number) {
    this._progress = Number.isFinite(value) ? value : -1.0;
    this.syncConfig();
  }

  get startFrame(): number {
    return this._startFrame;
  }
  set startFrame(value: number) {
    this._startFrame = Number.isFinite(value) ? value : -1.0;
    this.syncConfig();
  }

  get endFrame(): number {
    return this._endFrame;
  }
  set endFrame(value: number) {
    this._endFrame = Number.isFinite(value) ? value : -1.0;
    this.syncConfig();
  }

  get reducedMotionFrame(): number {
    return this._reducedMotionFrame;
  }
  set reducedMotionFrame(value: number) {
    this._reducedMotionFrame = Number.isFinite(value) ? value : -1.0;
    this.syncConfig();
  }

  get playSeq(): number {
    return this._playSeq;
  }
  set playSeq(value: number) {
    this._playSeq = value >>> 0;
    this.syncConfig();
  }

  get reducedMotion(): boolean {
    return this._reducedMotion;
  }
  set reducedMotion(value: boolean) {
    this._reducedMotion = Boolean(value);
    this.syncConfig();
  }

  get tint(): LottieColorInput | null {
    return this._tint;
  }
  set tint(value: LottieColorInput | null) {
    this._tint = value ?? null;
    this.syncConfig();
  }

  get slots(): LottieSlotsInput | null {
    return this._slots;
  }
  set slots(value: LottieSlotsInput | null) {
    this._slots = value ?? null;
    this.syncConfig();
  }

  get mirrorDirectional(): boolean {
    return this._mirrorDirectional;
  }
  set mirrorDirectional(value: boolean) {
    this._mirrorDirectional = Boolean(value);
    this.syncConfig();
  }

  get inheritTextColor(): boolean {
    return this._inheritTextColor;
  }
  set inheritTextColor(value: boolean) {
    this._inheritTextColor = Boolean(value);
    this.syncConfig();
  }

  get rtl(): boolean {
    return this._rtl;
  }
  set rtl(value: boolean) {
    this._rtl = Boolean(value);
    this.syncConfig();
  }

  get marker(): string | null {
    return this._marker;
  }
  set marker(value: string | null) {
    this._marker = value && value.length > 0 ? value : null;
    this.syncConfig();
  }

  get currentFrame(): number {
    return this.player ? this.player.playback.frame : 0.0;
  }

  findMarker(name: string): LottieMarker | null {
    return this.player ? this.player.findMarker(name) : null;
  }

  play(): void {
    this._playing = true;
    this._progress = -1.0;
    this.syncConfig();
  }

  pause(): void {
    this._playing = false;
    this.syncConfig();
  }

  restart(): void {
    this._playing = true;
    this._progress = -1.0;
    this._playSeq = (this._playSeq + 1) >>> 0;
    this.syncConfig();
  }

  connectedCallback(): void {
    if (!this.style.display) {
      this.style.display = 'inline-block';
    }
    if (!this.canvasEl && typeof document !== 'undefined') {
      const canvas = document.createElement('canvas');
      canvas.style.display = 'block';
      canvas.style.width = '100%';
      canvas.style.height = '100%';
      this.appendChild(canvas);
      this.canvasEl = canvas;
    }
    if (this.canvasEl && !this.player) {
      this.player = new NvLottieCanvasPlayer(this.canvasEl, {
        config: this.buildConfig(),
        onComplete: (frame: number) => {
          this.dispatchEvent(
            new CustomEvent<NvLottieCompleteDetail>('complete', {
              bubbles: false,
              composed: false,
              detail: { frame },
            }),
          );
        },
      });
    }
    if (typeof ResizeObserver !== 'undefined' && !this.resizeObserver) {
      this.resizeObserver = new ResizeObserver(() => {
        this.player?.renderNow();
      });
      this.resizeObserver.observe(this);
    }
    if (this._asset !== null) {
      this.syncAsset();
    } else if (this._json !== null) {
      this.syncJson();
    }
  }

  disconnectedCallback(): void {
    this.resizeObserver?.disconnect();
    this.resizeObserver = null;
    this.player?.dispose();
    this.player = null;
  }

  attributeChangedCallback(name: string, _oldValue: string | null, newValue: string | null): void {
    switch (name) {
      case 'playing':
        this._playing = parseBoolAttr(newValue, true);
        break;
      case 'loop-mode':
        this._loopMode = parseLoopModeInput(newValue as LottieLoopModeInput | null);
        break;
      case 'fit':
        this._fit = parseFitInput(newValue as LottieFitInput | null);
        break;
      case 'speed':
        this._speed = parseNumAttr(newValue, 1.0);
        break;
      case 'progress':
        this._progress = parseNumAttr(newValue, -1.0);
        break;
      case 'start-frame':
        this._startFrame = parseNumAttr(newValue, -1.0);
        break;
      case 'end-frame':
        this._endFrame = parseNumAttr(newValue, -1.0);
        break;
      case 'reduced-motion-frame':
        this._reducedMotionFrame = parseNumAttr(newValue, -1.0);
        break;
      case 'play-seq':
        this._playSeq = parseNumAttr(newValue, 0) >>> 0;
        break;
      case 'reduced-motion':
        this._reducedMotion = parseBoolAttr(newValue, false);
        break;
      case 'tint':
        this._tint = newValue && newValue.trim().length > 0 ? newValue.trim() : null;
        break;
      case 'mirror-directional':
        this._mirrorDirectional = parseBoolAttr(newValue, false);
        break;
      case 'inherit-text-color':
        this._inheritTextColor = parseBoolAttr(newValue, false);
        break;
      case 'rtl':
        this._rtl = parseBoolAttr(newValue, false);
        break;
      case 'marker':
        this._marker = newValue && newValue.length > 0 ? newValue : null;
        break;
      case 'json':
        this._json = newValue;
        this.syncJson();
        return;
      default:
        return;
    }
    this.syncConfig();
  }

  private buildConfig(): LottiePlaybackConfigInput {
    let flags = 0;
    if (this._reducedMotion) flags |= NvLottiePolicy.lottieFlagReducedMotion;
    if (this._mirrorDirectional) flags |= NvLottiePolicy.lottieFlagMirrorDirectional;
    if (this._inheritTextColor) flags |= NvLottiePolicy.lottieFlagInheritTextColor;
    return {
      playing: this._playing,
      loopMode: this._loopMode,
      fit: this._fit,
      flags,
      speed: this._speed,
      progress: this._progress,
      startFrame: this._startFrame,
      endFrame: this._endFrame,
      reducedMotionFrame: this._reducedMotionFrame,
      playSeq: this._playSeq,
      tint: this._tint,
      slots: this._slots,
      mirrorDirectional: this._mirrorDirectional,
      inheritTextColor: this._inheritTextColor,
      rtl: this._rtl,
      marker: this._marker,
    };
  }

  private syncConfig(): void {
    this.player?.setConfig(this.buildConfig());
  }

  private syncAsset(): void {
    this.player?.setAsset(this._asset);
  }

  private syncJson(): void {
    if (this._json === null) {
      this._asset = null;
      this.syncAsset();
      return;
    }
    const client = this._client ?? defaultLottieClient;
    if (!client) return;
    this._asset = compileLottieJsonCached(this._json, client);
    this.syncAsset();
  }
}

/**
 * Registers the `<nv-lottie>` Light-DOM Custom Element (idempotent).
 */
export function defineNvLottieElement(tagName = 'nv-lottie'): void {
  if (typeof customElements === 'undefined') return;
  if (!customElements.get(tagName)) {
    customElements.define(tagName, NvLottieElement);
  }
}

declare global {
  interface HTMLElementTagNameMap {
    'nv-lottie': NvLottieElement;
  }
}
