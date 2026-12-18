// @ts-check
/**
 * Browser implementation of the `Splash` hybrid module (`impl = "host"`), bound to Rust by
 * `nativeview_splash::export_splash_web_host!` and type-checked against the generated
 * `HybridSplashHost` (`web_host_js_typecheck`, [INV:web-host-generated-bindings]).
 *
 * Drives the declarative `#nv-splash` overlay and `#nv-splash-style` element injected by
 * `nv build -t web` (`packages/tools/cli/src/manifest/splash.rs`), supporting `data-nv-splash-hold`,
 * `preventAutoHide()`, `notifyFirstFrame()`, Web Animations API `Fade` / `ScaleFade` exits with
 * `prefers-reduced-motion: reduce` fallback, and exact `getBoundingClientRect()` icon metrics.
 */

import { NvSplashExitKindPolicy } from './nv_splash_exit_kind_policy.generated.js';
import { NvSplashPolicy } from './nv_splash_policy.generated.js';

/** @typedef {import('../ts/splash_hybrid.generated.js').HybridSplashHost} HybridSplashHost */
/** @typedef {import('../ts/splash_hybrid.generated.js').SplashExit} SplashExit */
/** @typedef {import('../ts/splash_hybrid.generated.js').SplashMetrics} SplashMetrics */
/** @typedef {import('../ts/splash_hybrid.generated.js').SplashState} SplashState */
/** @typedef {import('@nativeview/host').HybridHostRuntime} HybridHostRuntime */

export const WEB_SPLASH_ELEMENT_ID = 'nv-splash';
export const WEB_SPLASH_STYLE_ID = 'nv-splash-style';
export const WEB_SPLASH_IMAGE_ID = 'nv-splash-image';
export const WEB_SPLASH_HOLD_ATTR = 'data-nv-splash-hold';

const STATE_VISIBLE = /** @type {SplashState} */ (1);
const STATE_HIDING = /** @type {SplashState} */ (2);
const STATE_HIDDEN = /** @type {SplashState} */ (3);

export const SPLASH_DEFAULTS = Object.freeze({
  imageWidthDp: NvSplashPolicy.defaultImageWidthDp,
  minImageWidthDp: NvSplashPolicy.minImageWidthDp,
  maxImageWidthDp: NvSplashPolicy.maxImageWidthDp,
  exitDurationMs: NvSplashPolicy.defaultExitDurationMs,
  exitScaleX1000: NvSplashPolicy.defaultExitScaleX1000,
});

/**
 * Validates `exit` against {@link NvSplashPolicy}.
 * @param {SplashExit} exit
 * @returns {boolean}
 */
export function isValidSplashExit(exit) {
  if (!exit || typeof exit.durationMs !== 'number' || !Number.isFinite(exit.durationMs)) {
    return false;
  }
  if (exit.durationMs < 0 || exit.durationMs > NvSplashPolicy.maxExitDurationMs) {
    return false;
  }
  if (exit.kind === NvSplashExitKindPolicy.exitKindInstant) {
    return exit.durationMs === 0;
  }
  if (exit.kind === NvSplashExitKindPolicy.exitKindFade) {
    return true;
  }
  if (exit.kind === NvSplashExitKindPolicy.exitKindScaleFade) {
    return (
      typeof exit.scaleX1000 === 'number' &&
      Number.isFinite(exit.scaleX1000) &&
      exit.scaleX1000 >= NvSplashPolicy.minExitScaleX1000 &&
      exit.scaleX1000 <= NvSplashPolicy.maxExitScaleX1000
    );
  }
  return false;
}

/** @returns {Document | null} */
function getDocument() {
  return typeof globalThis.document === 'object' && globalThis.document !== null
    ? globalThis.document
    : null;
}

/** @returns {Window | null} */
function getWindow() {
  return typeof globalThis.window === 'object' && globalThis.window !== null
    ? globalThis.window
    : null;
}

/**
 * @param {Element | null} el
 */
function removeElement(el) {
  if (!el) return;
  if (typeof el.remove === 'function') {
    el.remove();
  } else if (el.parentNode && typeof el.parentNode.removeChild === 'function') {
    el.parentNode.removeChild(el);
  }
}

/**
 * @param {Document | null} doc
 */
function removeSplashDom(doc) {
  if (!doc || typeof doc.getElementById !== 'function') return;
  removeElement(doc.getElementById(WEB_SPLASH_ELEMENT_ID));
  removeElement(doc.getElementById(WEB_SPLASH_STYLE_ID));
}

/**
 * @param {Element | null} overlay
 * @returns {boolean}
 */
function isManualHold(overlay) {
  if (!overlay || typeof overlay.getAttribute !== 'function') return false;
  const raw = overlay.getAttribute(WEB_SPLASH_HOLD_ATTR);
  return typeof raw === 'string' && raw.trim().toLowerCase() === 'manual';
}

/**
 * @param {Window | null} win
 * @returns {boolean}
 */
function prefersReducedMotion(win) {
  if (!win || typeof win.matchMedia !== 'function') return false;
  try {
    return Boolean(win.matchMedia('(prefers-reduced-motion: reduce)')?.matches);
  } catch {
    return false;
  }
}

/**
 * @param {unknown} v
 * @returns {number}
 */
function nonNegFinite(v) {
  return typeof v === 'number' && Number.isFinite(v) && v >= 0 ? v : 0;
}

/** @type {{ notifyFirstFrame: () => boolean } | null} */
let activeController = null;

/**
 * Called by the web shell after the application renders its first frame.
 * Dismisses `#nv-splash` synchronously when `data-nv-splash-hold` is not `"manual"` and
 * `preventAutoHide()` has not been called.
 *
 * @returns {boolean} `true` if the splash overlay was dismissed.
 */
export function notifyFirstFrame() {
  if (activeController) {
    return activeController.notifyFirstFrame();
  }
  const doc = getDocument();
  if (!doc || typeof doc.getElementById !== 'function') return false;
  const overlay = doc.getElementById(WEB_SPLASH_ELEMENT_ID);
  if (!overlay || isManualHold(overlay)) return false;
  removeSplashDom(doc);
  return true;
}

/**
 * Creates a browser `HybridSplashHost` controlling `#nv-splash` and `#nv-splash-image`.
 * @param {undefined} _events
 * @param {HybridHostRuntime} rt
 * @returns {HybridSplashHost & { notifyFirstFrame(): boolean }}
 */
export function createSplashHost(_events, rt) {
  let prevented = false;
  let hiding = false;
  let hidden = false;
  /** @type {Animation | null} */
  let activeAnimation = null;

  /** @returns {SplashState} */
  function currentState() {
    if (hiding) return STATE_HIDING;
    if (hidden) return STATE_HIDDEN;
    const doc = getDocument();
    const overlay =
      doc && typeof doc.getElementById === 'function'
        ? doc.getElementById(WEB_SPLASH_ELEMENT_ID)
        : null;
    return overlay ? STATE_VISIBLE : STATE_HIDDEN;
  }

  /** @param {Document | null} doc */
  function finalizeHide(doc) {
    removeSplashDom(doc);
    activeAnimation = null;
    hiding = false;
    hidden = true;
  }

  const host = {
    preventAutoHide() {
      prevented = true;
    },

    notifyFirstFrame() {
      if (currentState() !== STATE_VISIBLE) return false;
      const doc = getDocument();
      const overlay =
        doc && typeof doc.getElementById === 'function'
          ? doc.getElementById(WEB_SPLASH_ELEMENT_ID)
          : null;
      if (!overlay) {
        hidden = true;
        return false;
      }
      if (prevented || isManualHold(overlay)) {
        return false;
      }
      finalizeHide(doc);
      return true;
    },

    /** @param {SplashExit} exit */
    hide(exit) {
      if (!isValidSplashExit(exit)) {
        throw rt.fail(rt.InvalidArg, 'invalid splash exit parameters');
      }
      const st = currentState();
      if (st === STATE_HIDING || st === STATE_HIDDEN) {
        return;
      }
      const doc = getDocument();
      const win = getWindow();
      const overlay =
        doc && typeof doc.getElementById === 'function'
          ? doc.getElementById(WEB_SPLASH_ELEMENT_ID)
          : null;
      if (!overlay) {
        hidden = true;
        return;
      }

      const reduced = prefersReducedMotion(win);
      if (exit.kind === NvSplashExitKindPolicy.exitKindInstant || exit.durationMs === 0) {
        finalizeHide(doc);
        return;
      }
      if (typeof overlay.animate !== 'function') {
        finalizeHide(doc);
        return;
      }

      /** @type {Keyframe[]} */
      let keyframes;
      if (exit.kind === NvSplashExitKindPolicy.exitKindScaleFade && !reduced) {
        const scale = exit.scaleX1000 / NvSplashPolicy.exitScaleIdentityX1000;
        keyframes = [
          { opacity: 1, transform: 'scale(1)' },
          { opacity: 0, transform: `scale(${scale})` },
        ];
      } else {
        keyframes = [{ opacity: 1 }, { opacity: 0 }];
      }

      hiding = true;
      if (overlay instanceof Object && 'style' in overlay && overlay.style) {
        /** @type {HTMLElement} */ (overlay).style.pointerEvents = 'none';
      }
      let anim = null;
      try {
        anim = overlay.animate(keyframes, {
          duration: exit.durationMs,
          easing: 'ease-out',
          fill: 'forwards',
        });
      } catch {
        finalizeHide(doc);
        return;
      }

      activeAnimation = anim;
      if (anim && anim.finished && typeof anim.finished.then === 'function') {
        anim.finished.then(
          () => {
            if (activeAnimation === anim) {
              finalizeHide(doc);
            }
          },
          () => {
            if (activeAnimation === anim) {
              finalizeHide(doc);
            }
          },
        );
      } else {
        finalizeHide(doc);
      }
    },

    state() {
      return currentState();
    },

    /** @returns {SplashMetrics} */
    metrics() {
      const st = currentState();
      const visible = st !== STATE_HIDDEN;
      const doc = getDocument();
      const win = getWindow();
      const viewportWidth = nonNegFinite(win?.innerWidth ?? doc?.documentElement?.clientWidth ?? 0);
      const viewportHeight = nonNegFinite(
        win?.innerHeight ?? doc?.documentElement?.clientHeight ?? 0,
      );

      let hasIconRect = false;
      let iconX = 0;
      let iconY = 0;
      let iconWidth = 0;
      let iconHeight = 0;

      const img =
        doc && typeof doc.getElementById === 'function'
          ? doc.getElementById(WEB_SPLASH_IMAGE_ID)
          : null;
      if (img && typeof img.getBoundingClientRect === 'function') {
        const rect = img.getBoundingClientRect();
        if (
          rect &&
          typeof rect.left === 'number' &&
          Number.isFinite(rect.left) &&
          typeof rect.top === 'number' &&
          Number.isFinite(rect.top) &&
          typeof rect.width === 'number' &&
          Number.isFinite(rect.width) &&
          typeof rect.height === 'number' &&
          Number.isFinite(rect.height) &&
          rect.width > 0 &&
          rect.height > 0
        ) {
          hasIconRect = true;
          iconX = rect.left;
          iconY = rect.top;
          iconWidth = rect.width;
          iconHeight = rect.height;
        }
      }

      return {
        visible,
        hasIconRect,
        iconX,
        iconY,
        iconWidth,
        iconHeight,
        viewportWidth,
        viewportHeight,
      };
    },

    dispose() {
      const wasHiding = hiding;
      if (activeAnimation && typeof activeAnimation.cancel === 'function') {
        try {
          activeAnimation.cancel();
        } catch {
          // Ignore cancel errors during teardown.
        }
      }
      activeAnimation = null;
      hiding = false;
      if (wasHiding) {
        removeSplashDom(getDocument());
        hidden = true;
      }
      if (activeController === host) {
        activeController = null;
      }
    },
  };

  activeController = host;
  return host;
}
