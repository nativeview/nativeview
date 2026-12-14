// @ts-check
/**
 * Browser implementation of the `Linking` hybrid module (`impl = "host"`), bound to Rust by the
 * generated `nativeview_linking::export_linking_web_host!` wasm-bindgen glue. Type-checked against
 * the generated `HybridLinkingHost` (`web_host_js_typecheck`, [INV:web-host-generated-bindings]).
 *
 * Browser effects only: the Rust `LinkingBackend` view validates every URL against the
 * `nativeview_linking::contract` policy before it reaches `openUrl` / `canOpenUrl`, and validates
 * what `takePendingUrl` returns.
 */

/** @typedef {import('../ts/linking_hybrid.generated.js').HybridLinkingHost} HybridLinkingHost */
/** @typedef {import('@nativeview/host').HybridHostRuntime} HybridHostRuntime */

/**
 * The page's launch URL, read once when the wasm module loads (before the app can rewrite it with
 * `history.pushState`); each host instance offers it once. The page shares one host across its
 * surfaces, so the launch deep link is claimed once, by whichever surface drains first.
 */
const launchUrl = typeof location !== 'undefined' && typeof location.href === 'string' ? location.href : null;

/** @returns {boolean} */
function canOpenWindows() {
  return typeof window !== 'undefined' && typeof window.open === 'function';
}

/** @implements {HybridLinkingHost} */
class WebLinkingHost {
  /** @param {HybridHostRuntime} rt */
  constructor(rt) {
    this.rt = rt;
    /** @type {string | null} */
    this.pending = launchUrl;
  }

  /** @param {string} url */
  openUrl(url) {
    if (!canOpenWindows()) throw this.rt.fail(this.rt.Unsupported, 'window.open is unavailable');
    try {
      window.open(url, '_blank', 'noopener,noreferrer');
    } catch (err) {
      throw this.rt.fromDomError(err, this.rt.Unsupported);
    }
  }

  /** @param {string} _url */
  canOpenUrl(_url) {
    return canOpenWindows();
  }

  takePendingUrl() {
    const url = this.pending;
    this.pending = null;
    return url;
  }

  isAppClip() {
    return false;
  }

  /** @param {number} _position */
  presentAppClipOverlay(_position) {
    throw this.rt.fail(this.rt.Unsupported, 'App Clip overlay is only supported on iOS');
  }

  dismissAppClipOverlay() {
    throw this.rt.fail(this.rt.Unsupported, 'App Clip overlay is only supported on iOS');
  }
}

/** @type {import('../ts/linking_hybrid.generated.js').CreateLinkingHost} */
export const createLinkingHost = (_events, rt) => new WebLinkingHost(rt);
