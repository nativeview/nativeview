// @ts-check
/**
 * Browser realization of the `AppScene` hybrid module (`impl = "host"`), bound to Rust by the
 * generated `nativeview_app_scene::export_app_scene_web_host!` glue (ADR-018) and type-checked
 * against the generated `HybridAppSceneHost` (`web_host_js_typecheck`).
 *
 * The surface state machine (window graph, singletons, close veto, toggle debounce, flyout
 * placement, extension popup clamping) and the shared `validate_*` contract run in Rust
 * (`nativeview_app_scene_web::WebAppScene`) before any call reaches this host, so this host only
 * realizes what Rust decided:
 *
 * - `openSurface(spec)` realizes an already validated and placed surface, names it and returns
 *   the id (`window.open` popup, Document PiP window, DOM `[popover]`, the extension popup
 *   document itself, or the page for `Primary`). It keeps the spec (title, bounds, initial props)
 *   so a hibernated surface can be realized again.
 * - `setSurfaceState(id, Hibernated)` tears the browser surface down but keeps it; any other state
 *   realizes it again from the kept spec, title and bounds.
 * - A surface the browser closes or light-dismisses on its own is reported through
 *   `events.surfaceLifecycle(id, Closed | DismissedOutside)`; Rust then closes or hibernates it.
 * - `toggleSurface`, `reanchorFlyout` and `respondCloseRequest` are state-machine operations Rust
 *   never forwards.
 */

/** @typedef {import('../ts/app_scene_hybrid.generated.ts').HybridAppSceneHost} HybridAppSceneHost */
/** @typedef {import('../ts/app_scene_hybrid.generated.ts').HybridAppSceneEvents} HybridAppSceneEvents */
/** @typedef {import('../ts/app_scene_hybrid.generated.ts').AppSceneCapabilities} AppSceneCapabilities */
/** @typedef {import('../ts/app_scene_hybrid.generated.ts').SurfaceOpenSpec} SurfaceOpenSpec */
/** @typedef {import('../ts/app_scene_hybrid.generated.ts').ScreenRect} ScreenRect */
/** @typedef {import('../ts/app_scene_hybrid.generated.ts').DisplayInfo} DisplayInfo */
/** @typedef {import('../ts/app_scene_hybrid.generated.ts').SceneState} SceneState */
/** @typedef {import('../ts/app_scene_hybrid.generated.ts').AppPresence} AppPresence */
/** @typedef {Parameters<import('../ts/app_scene_hybrid.generated.ts').CreateAppSceneHost>[1]} Status */

// Enum values the host branches on, checked against the generated enums by `@satisfies`.
const Role = /** @satisfies {typeof import('../ts/app_scene_hybrid.generated.ts').SurfaceRole} */ ({
  Primary: 1, Secondary: 2, FloatingPanel: 3, PictureInPicture: 4, AnchoredFlyout: 5, Sheet: 6,
});
const Anchor = /** @satisfies {typeof import('../ts/app_scene_hybrid.generated.ts').FlyoutAnchorKind} */ ({
  None: 0, StatusItem: 1, SurfaceRect: 2, ScreenRect: 3,
});
const Dismiss = /** @satisfies {typeof import('../ts/app_scene_hybrid.generated.ts').DismissPolicy} */ ({
  Manual: 0, Transient: 1,
});
const State = /** @satisfies {typeof import('../ts/app_scene_hybrid.generated.ts').SceneState} */ ({
  Normal: 0, Minimized: 1, Maximized: 2, Fullscreen: 3, Hibernated: 4,
});
const Lifecycle = /** @satisfies {typeof import('../ts/app_scene_hybrid.generated.ts').SurfaceLifecycleKind} */ ({
  Opened: 1, Shown: 2, Hibernated: 3, CloseRequested: 4, Closed: 5, Focused: 6, Blurred: 7,
  DismissedOutside: 8, DismissedEscape: 9,
});
const Presence = /** @satisfies {typeof import('../ts/app_scene_hybrid.generated.ts').AppPresence} */ ({
  Standard: 1, Accessory: 2, Adaptive: 3,
});

/** @typedef {{ setBadgeText(details: { text: string }): unknown }} ExtensionAction */
/** @typedef {{ requestWindow(options: { width: number, height: number }): Promise<Window> }} DocumentPip */
/**
 * @typedef {{
 *   action: ExtensionAction | null,
 *   extension: boolean,
 *   pip: DocumentPip | null,
 *   navigatorBadge: boolean,
 *   popover: boolean,
 *   backdrop: boolean,
 * }} BrowserEnv
 */
/** @typedef {'primary' | 'document' | 'window' | 'pip' | 'popover'} SurfaceKind */
/**
 * @typedef {{
 *   kind: SurfaceKind,
 *   spec: SurfaceOpenSpec,
 *   title: string,
 *   bounds: ScreenRect,
 *   live: object | null,
 *   handle: Window | HTMLElement | null,
 * }} Surface
 * `live` is the token of the current realization (`null` while hibernated or closed by the
 * browser); listeners of an older realization see a different token and stay silent.
 */

/** @param {unknown} v */
const num = (v) => {
  const x = Number(v);
  return Number.isFinite(x) ? x : 0;
};
/** @param {number} v */
const px = (v) => `${Math.max(1, Math.round(v))}px`;

/** @returns {ExtensionAction | null} */
function extensionAction() {
  const g = /** @type {{ chrome?: { action?: Partial<ExtensionAction> }, browser?: { action?: Partial<ExtensionAction> } }} */ (globalThis);
  for (const api of [g.chrome, g.browser]) {
    if (api?.action && typeof api.action.setBadgeText === 'function') return /** @type {ExtensionAction} */ (api.action);
  }
  return null;
}

/** Feature detection of the page this host runs in (`null`: no DOM). @returns {BrowserEnv | null} */
function probe() {
  if (typeof window === 'undefined' || typeof document === 'undefined') return null;
  const g = /** @type {{ chrome?: { runtime?: unknown }, browser?: { runtime?: unknown } }} */ (globalThis);
  const action = extensionAction();
  const protocol = window.location?.protocol ?? '';
  const extensionOrigin = ['chrome-extension:', 'moz-extension:', 'safari-web-extension:'].includes(protocol);
  const pip = /** @type {{ documentPictureInPicture?: Partial<DocumentPip> }} */ (window).documentPictureInPicture;
  const css = typeof CSS !== 'undefined' && typeof CSS.supports === 'function' ? CSS : null;
  return {
    action,
    extension: action !== null || (extensionOrigin && Boolean(g.chrome?.runtime || g.browser?.runtime)),
    pip: pip && typeof pip.requestWindow === 'function' ? /** @type {DocumentPip} */ (pip) : null,
    navigatorBadge: typeof navigator !== 'undefined' && typeof navigator.setAppBadge === 'function',
    popover: typeof HTMLElement !== 'undefined' && typeof HTMLElement.prototype?.showPopover === 'function',
    backdrop: css !== null && (css.supports('backdrop-filter', 'blur(1px)') || css.supports('-webkit-backdrop-filter', 'blur(1px)')),
  };
}

/** A non-negative integer badge `navigator.setAppBadge(count)` can carry, else `null` (flag badge). @param {string} label */
function badgeCount(label) {
  const trimmed = label.trim();
  if (!/^\d+$/.test(trimmed)) return null;
  const n = Number(trimmed);
  return n <= Number.MAX_SAFE_INTEGER ? n : null;
}

/** Swallows the rejection of a fire-and-forget browser promise. @param {unknown} r */
function detach(r) {
  if (r instanceof Promise) r.catch(() => {});
}

/** @implements {HybridAppSceneHost} */
class WebAppSceneHost {
  /**
   * @param {HybridAppSceneEvents} events
   * @param {Status} status
   */
  constructor(events, status) {
    this.events = events;
    this.status = status;
    // Bridge until the generated status table carries `fail` / `fromDomError` (hybrid-web
    // generator fix): delete these two fallbacks then and call `status.*` directly.
    const s = /** @type {Status & { fail?: (code: number, message: string) => Error, fromDomError?: (err: unknown, fallback: number) => Error }} */ (status);
    /** @type {(code: number, message: string) => Error} */
    this.fail = s.fail?.bind(s) ?? ((code, message) => Object.assign(new Error(message), { code }));
    /** @type {(err: unknown, fallback: number) => Error} */
    this.fromDomError = s.fromDomError?.bind(s) ?? ((err, fallback) => {
      const name = err !== null && typeof err === 'object' && 'name' in err ? String(err.name) : '';
      return this.fail(name === 'NotAllowedError' || name === 'SecurityError' ? status.PermissionDenied : fallback, name || String(err));
    });
    this.env = probe();
    /** @type {Map<number, Surface>} */
    this.surfaces = new Map();
    this.nextId = 1;
    // DOM ids and popup target names stay distinct across wasm instances sharing one page.
    const g = /** @type {{ __nvAppSceneHosts?: number }} */ (globalThis);
    g.__nvAppSceneHosts = (g.__nvAppSceneHosts ?? 0) + 1;
    this.prefix = `${g.__nvAppSceneHosts}-`;
  }

  dispose() {
    for (const surface of this.surfaces.values()) this.hide(surface);
    this.surfaces.clear();
  }

  /** @param {string} message @returns {never} */
  unsupported(message) {
    throw this.fail(this.status.Unsupported, message);
  }

  /** @returns {BrowserEnv} */
  browser() {
    return this.env ?? this.unsupported('no browser DOM');
  }

  /** @param {number} id @returns {Surface} */
  surface(id) {
    return this.surfaces.get(id) ?? this.unsupported(`surface ${id} is not realized`);
  }

  /** @param {SurfaceOpenSpec} spec @returns {SurfaceKind} */
  kindOf(spec) {
    const env = this.browser();
    switch (spec.role) {
      case Role.Primary:
        return 'primary';
      case Role.Secondary:
      case Role.FloatingPanel:
        return typeof window.open === 'function' ? 'window' : this.unsupported('window.open unavailable');
      case Role.PictureInPicture:
        return env.pip ? 'pip' : this.unsupported('documentPictureInPicture unavailable');
      case Role.AnchoredFlyout:
        if (spec.anchorKind === Anchor.StatusItem) {
          return env.extension ? 'document' : this.unsupported('status-item flyouts need an extension action');
        }
        return env.popover ? 'popover' : this.unsupported('Popover API unavailable');
      default:
        return this.unsupported('sheets are not available in browsers');
    }
  }

  /**
   * The browser closed or dismissed a realization on its own: forget it and tell Rust.
   * @param {number} id
   * @param {Surface} surface
   * @param {object} token
   * @param {boolean} dismissed
   */
  closedByBrowser(id, surface, token, dismissed) {
    if (surface.live !== token) return;
    surface.live = null;
    surface.handle = null;
    this.events.surfaceLifecycle(id, dismissed ? Lifecycle.DismissedOutside : Lifecycle.Closed);
  }

  /** @param {number} id @param {Surface} surface */
  realize(id, surface) {
    const token = {};
    const { title, bounds } = surface;
    try {
      switch (surface.kind) {
        case 'primary':
          break;
        case 'document':
          this.resizeDocument(bounds);
          break;
        case 'window': {
          const features = `popup=yes,width=${Math.max(1, Math.round(bounds.width))},height=${Math.max(1, Math.round(bounds.height))},resizable=yes,scrollbars=yes`;
          const popup = window.open('', `nv-surface-${this.prefix}${id}`, features);
          if (!popup) throw this.fail(this.status.PermissionDenied, 'popup blocked');
          surface.handle = popup;
          this.mountRoot(popup, `nv-popup-root-${this.prefix}${id}`, title);
          popup.addEventListener('beforeunload', () => this.closedByBrowser(id, surface, token, false), { once: true });
          break;
        }
        case 'pip':
          this.browser().pip?.requestWindow({ width: Math.max(1, Math.round(bounds.width)), height: Math.max(1, Math.round(bounds.height)) }).then(
            (pip) => {
              if (surface.live !== token) {
                pip.close();
                return;
              }
              this.mountRoot(pip, `nv-pip-root-${this.prefix}${id}`, surface.title);
              pip.addEventListener('pagehide', () => this.closedByBrowser(id, surface, token, false), { once: true });
              surface.handle = pip;
            },
            () => this.closedByBrowser(id, surface, token, false),
          );
          break;
        case 'popover': {
          const transient = surface.spec.dismiss === Dismiss.Transient;
          const el = document.createElement('div');
          el.id = `nv-flyout-root-${this.prefix}${id}`;
          el.setAttribute('popover', transient ? 'auto' : 'manual');
          Object.assign(el.style, { position: 'fixed', margin: '0' });
          this.placePopover(el, bounds);
          surface.handle = el;
          document.body.appendChild(el);
          if (transient) {
            el.addEventListener('toggle', (ev) => {
              if (/** @type {ToggleEvent} */ (ev).newState !== 'closed' || surface.live !== token) return;
              el.remove();
              this.closedByBrowser(id, surface, token, true);
            });
          }
          el.showPopover();
          break;
        }
      }
    } catch (err) {
      this.hide(surface);
      throw this.rethrow(err);
    }
    surface.live = token;
  }

  /** A status error passes through; anything else the browser threw maps by its DOM name. @param {unknown} err */
  rethrow(err) {
    return err !== null && typeof err === 'object' && 'code' in err ? err : this.fromDomError(err, this.status.InternalError);
  }

  /** Tears the browser realization down; listeners of it go silent. @param {Surface} surface */
  hide(surface) {
    const handle = surface.handle;
    surface.live = null;
    surface.handle = null;
    if (handle === null) return;
    if (handle instanceof HTMLElementCtor()) {
      if (typeof handle.hidePopover === 'function' && handle.matches(':popover-open')) handle.hidePopover();
      handle.remove();
    } else {
      /** @type {Window} */ (handle).close();
    }
  }

  /** @param {Window} win @param {string} rootId @param {string} title */
  mountRoot(win, rootId, title) {
    win.document.title = title;
    if (!win.document.getElementById(rootId)) {
      const root = win.document.createElement('div');
      root.id = rootId;
      win.document.body.appendChild(root);
    }
  }

  /** @param {HTMLElement} el @param {ScreenRect} b */
  placePopover(el, b) {
    Object.assign(el.style, { left: `${Math.round(b.x)}px`, top: `${Math.round(b.y)}px`, width: px(b.width), height: px(b.height) });
  }

  /** Sizes the extension popup document (Rust already clamped to 800×600). @param {ScreenRect} b */
  resizeDocument(b) {
    const root = document.documentElement;
    Object.assign(root.style, { width: px(b.width), height: px(b.height) });
    if (document.body) Object.assign(document.body.style, { width: px(b.width), height: px(b.height), margin: '0' });
  }

  /** @returns {AppSceneCapabilities} */
  capabilities() {
    const env = this.env;
    const extension = env?.extension ?? false;
    return {
      supportsMultiSurface: env !== null,
      supportsAccessoryMode: false,
      supportsAnchoredFlyout: env !== null && (extension || env.popover),
      supportsStatusItemAnchor: extension,
      supportsGlobalPositioning: false,
      supportsSheet: false,
      supportsPip: env?.pip != null,
      supportsBackdropMaterial: env?.backdrop ?? false,
      supportsAppBadge: env !== null && (extension || env.navigatorBadge),
      reserved0: 0,
      reserved1: 0,
      reserved2: 0,
    };
  }

  /** @param {AppPresence} presence */
  setAppPresence(presence) {
    this.browser();
    if (presence !== Presence.Standard) this.unsupported('browsers have no accessory presence');
  }

  /** @param {string | null | undefined} label `undefined` until the generator passes `null` for `None`. */
  setAppBadge(label) {
    const env = this.browser();
    const text = label ?? null;
    try {
      if (env.action) {
        detach(env.action.setBadgeText({ text: text ?? '' }));
      } else if (env.navigatorBadge) {
        const count = text === null ? null : badgeCount(text);
        if (text === null) detach(navigator.clearAppBadge?.());
        else detach(count === null ? navigator.setAppBadge() : navigator.setAppBadge(count));
      } else {
        this.unsupported('no badge API');
      }
    } catch (err) {
      throw this.rethrow(err);
    }
  }

  requestAppQuit() {
    this.unsupported('a page cannot quit the browser');
  }

  /** @param {SurfaceOpenSpec} spec */
  openSurface(spec) {
    const kind = this.kindOf(spec);
    if (this.nextId > 0xffff_ffff) throw this.fail(this.status.InternalError, 'surface ids exhausted');
    const id = this.nextId++;
    /** @type {Surface} */
    const surface = { kind, spec, title: spec.title, bounds: spec.initialBounds, live: null, handle: null };
    this.realize(id, surface);
    this.surfaces.set(id, surface);
    return id;
  }

  toggleSurface() {
    return this.unsupported('toggling runs in the Rust WebAppScene');
  }

  /** @param {number} surfaceId @param {boolean} _force */
  closeSurface(surfaceId, _force) {
    const surface = this.surfaces.get(surfaceId);
    if (!surface) return;
    this.surfaces.delete(surfaceId);
    this.hide(surface);
  }

  /** @param {number} surfaceId */
  focusSurface(surfaceId) {
    const surface = this.surface(surfaceId);
    if (surface.kind === 'primary') window.focus();
    else if (surface.handle) surface.handle.focus();
    else this.unsupported(`surface ${surfaceId} has no focusable browser window`);
  }

  /** @param {number} surfaceId @param {string} title */
  setSurfaceTitle(surfaceId, title) {
    const surface = this.surface(surfaceId);
    surface.title = title;
    if (surface.kind === 'primary') document.title = title;
    else if (surface.kind === 'window' || surface.kind === 'pip') {
      if (surface.handle) /** @type {Window} */ (surface.handle).document.title = title;
    } else this.unsupported('popovers and extension popups have no title');
  }

  /** @param {number} surfaceId @param {ScreenRect} bounds */
  setSurfaceBounds(surfaceId, bounds) {
    const surface = this.surface(surfaceId);
    if (surface.kind === 'primary') this.unsupported('a page cannot move its own window');
    surface.bounds = bounds;
    const handle = surface.handle;
    if (surface.kind === 'document') {
      if (surface.live) this.resizeDocument(bounds);
    } else if (handle instanceof HTMLElementCtor()) {
      this.placePopover(handle, bounds);
    } else if (handle) {
      /** @type {Window} */ (handle).resizeTo(Math.max(1, Math.round(bounds.width)), Math.max(1, Math.round(bounds.height)));
    }
  }

  /** @param {number} surfaceId @param {SceneState} state */
  setSurfaceState(surfaceId, state) {
    const surface = this.surface(surfaceId);
    if (state === State.Hibernated) this.hide(surface);
    else if (surface.live === null) this.realize(surfaceId, surface);
  }

  reanchorFlyout() {
    this.unsupported('flyout placement runs in the Rust WebAppScene');
  }

  respondCloseRequest() {
    this.unsupported('close requests run in the Rust WebAppScene');
  }

  /** The page's screen: `visualViewport`, else the available screen area, is the work area. @returns {DisplayInfo[]} */
  listDisplays() {
    if (typeof window === 'undefined' || !window.screen) this.unsupported('no window.screen');
    const s = /** @type {Screen & { availLeft?: number, availTop?: number }} */ (window.screen);
    const vv = window.visualViewport;
    const width = num(s.width) > 0 ? num(s.width) : 1024;
    const height = num(s.height) > 0 ? num(s.height) : 768;
    /** @type {[number, number, number, number]} */
    let work = [0, 0, width, height];
    if (vv && num(vv.width) > 0 && num(vv.height) > 0) work = [num(vv.offsetLeft), num(vv.offsetTop), num(vv.width), num(vv.height)];
    else if (num(s.availWidth) > 0 && num(s.availHeight) > 0) work = [num(s.availLeft), num(s.availTop), num(s.availWidth), num(s.availHeight)];
    const dpr = num(window.devicePixelRatio);
    return [{
      displayId: 1,
      boundsX: 0,
      boundsY: 0,
      boundsWidth: width,
      boundsHeight: height,
      workX: work[0],
      workY: work[1],
      workWidth: work[2],
      workHeight: work[3],
      scaleFactor: dpr > 0 ? dpr : 1,
      isPrimary: true,
      reserved0: 0,
      reserved1: 0,
      reserved2: 0,
    }];
  }
}

/** `HTMLElement`, or a class nothing is an instance of where the DOM has none. */
function HTMLElementCtor() {
  return typeof HTMLElement === 'undefined' ? class {} : HTMLElement;
}

/** @type {import('../ts/app_scene_hybrid.generated.ts').CreateAppSceneHost} */
export const createAppSceneHost = (events, status) => new WebAppSceneHost(events, status);
