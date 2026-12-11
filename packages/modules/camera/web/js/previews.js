// @ts-check
/**
 * Camera preview binding of the browser camera host. `CameraWebSystem` (Rust) renders
 * `nv.camera.preview` rows as `<video>` elements carrying the session and mirror attributes, and
 * dispatches `config.previewEvent` on the element when it connects or its row changes. The host
 * binds the session's `MediaStream` (`srcObject`, play / pause) and owns the `scale` mirror of
 * `auto` previews (front cameras mirror). A `MutationObserver`, live only while a preview is bound,
 * releases the stream of removed elements.
 */

/** @typedef {import('./session.js').Session} Session */
/** @typedef {Parameters<import('../ts/camera_hybrid.generated.js').CreateCameraHost>[2]} Config */

export class Previews {
  /**
   * @param {Config} config
   * @param {(sessionId: number) => Session | undefined} session
   */
  constructor(config, session) {
    this.config = config;
    this.session = session;
    /** @type {Set<HTMLVideoElement>} */
    this.bound = new Set();
    /** @type {MutationObserver | null} */
    this.observer = null;
    /** @param {Event} e */
    this.onEvent = (e) => {
      if (e.target instanceof HTMLVideoElement) this.bind(e.target);
    };
    this.doc = typeof document !== 'undefined' ? document : null;
    this.doc?.addEventListener(config.previewEvent, this.onEvent, true);
  }

  /** @param {HTMLVideoElement} el */
  sessionOf(el) {
    return Number(el.getAttribute(this.config.sessionAttr)) || 0;
  }

  /**
   * (Re)binds `el` to the session its attribute names.
   * @param {HTMLVideoElement} el
   */
  bind(el) {
    const s = this.session(this.sessionOf(el));
    el.muted = true;
    el.playsInline = true;
    if (el.getAttribute(this.config.mirrorAttr) === this.config.mirrorAuto) el.style.scale = s?.isFront ? '-1 1' : '';
    if (s?.stream && el.isConnected) {
      this.bound.add(el);
      if (el.srcObject !== s.stream) el.srcObject = s.stream;
      if (s.active) el.play().catch(() => {});
      else el.pause();
    } else {
      this.release(el);
    }
    this.observe();
  }

  /**
   * Re-applies every bound preview of `sessionId` and adopts unbound previews of the document
   * naming it (a preview rendered before its session opened).
   * @param {number} sessionId
   */
  rebind(sessionId) {
    for (const el of this.bound) if (this.sessionOf(el) === sessionId || !el.isConnected) this.bind(el);
    const selector = `video[${this.config.sessionAttr}="${sessionId}"]`;
    this.doc?.querySelectorAll(selector).forEach((el) => {
      if (el instanceof HTMLVideoElement && !this.bound.has(el)) this.bind(el);
    });
  }

  /** @param {HTMLVideoElement} el */
  release(el) {
    this.bound.delete(el);
    if (el.srcObject) {
      el.pause();
      el.srcObject = null;
    }
  }

  /** A ready (decoding) preview of `sessionId`, for snapshots. @param {number} sessionId */
  ready(sessionId) {
    for (const el of this.bound) {
      if (el.isConnected && this.sessionOf(el) === sessionId && el.readyState >= 2 && el.videoWidth > 0 && el.videoHeight > 0) return el;
    }
    return null;
  }

  observe() {
    if (this.bound.size > 0 && !this.observer) {
      this.observer = new MutationObserver(() => {
        for (const el of this.bound) if (!el.isConnected) this.release(el);
        this.observe();
      });
      this.observer.observe(document, { childList: true, subtree: true });
    } else if (this.bound.size === 0 && this.observer) {
      this.observer.disconnect();
      this.observer = null;
    }
  }

  dispose() {
    this.doc?.removeEventListener(this.config.previewEvent, this.onEvent, true);
    for (const el of this.bound) this.release(el);
    this.observe();
  }
}

/** Marker the generated glue calls so `wasm-bindgen` ships this module beside `host.js`. */
export function nvHostModule() {}
