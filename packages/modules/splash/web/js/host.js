// @ts-check
/**
 * Browser implementation of the `Splash` hybrid module (`impl = "host"`), bound to Rust by
 * `nativeview_splash::export_splash_web_host!` and type-checked against the generated
 * `HybridSplashHost` (`web_host_js_typecheck`, [INV:web-host-generated-bindings]).
 */

import { NvSplashPolicy } from './nv_splash_policy.generated.js';

/** @typedef {import('../ts/splash_hybrid.generated.js').HybridSplashHost} HybridSplashHost */
/** @typedef {import('../ts/splash_hybrid.generated.js').SplashExit} SplashExit */
/** @typedef {import('../ts/splash_hybrid.generated.js').SplashMetrics} SplashMetrics */
/** @typedef {import('../ts/splash_hybrid.generated.js').SplashState} SplashState */
/** @typedef {import('@nativeview/host').HybridHostRuntime} HybridHostRuntime */

const STATE_HIDDEN = /** @type {SplashState} */ (3);
const EXIT_INSTANT = 1;
const EXIT_FADE = 2;
const EXIT_SCALE_FADE = 3;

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
  if (exit.kind === EXIT_INSTANT) {
    return exit.durationMs === 0;
  }
  if (exit.kind === EXIT_FADE) {
    return true;
  }
  if (exit.kind === EXIT_SCALE_FADE) {
    return (
      typeof exit.scaleX1000 === 'number' &&
      exit.scaleX1000 >= NvSplashPolicy.minExitScaleX1000 &&
      exit.scaleX1000 <= NvSplashPolicy.maxExitScaleX1000
    );
  }
  return false;
}

/**
 * Creates a browser `HybridSplashHost`. Full DOM overlay control lands in Slice 3.
 * @param {undefined} _events
 * @param {HybridHostRuntime} rt
 * @returns {HybridSplashHost}
 */
export function createSplashHost(_events, rt) {
  return {
    preventAutoHide() {},
    hide(exit) {
      if (!isValidSplashExit(exit)) {
        throw rt.error(rt.status.InvalidArg, 'invalid splash exit parameters');
      }
    },
    state() {
      return STATE_HIDDEN;
    },
    metrics() {
      return {
        visible: false,
        hasIconRect: false,
        iconX: 0,
        iconY: 0,
        iconWidth: 0,
        iconHeight: 0,
        viewportWidth: 0,
        viewportHeight: 0,
      };
    },
  };
}
