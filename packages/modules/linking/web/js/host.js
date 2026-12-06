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

/** @typedef {import('../ts/linking_hybrid.generated.ts').HybridLinkingHost} HybridLinkingHost */
/** @typedef {typeof import('@nativeview/host').ModStatus} ModStatusTable */

/**
 * The page's launch URL, read once when the wasm module loads (before the app can rewrite it with
 * `history.pushState`); every host instance offers it once, so a host recreated with its runtime
 * replays the launch deep link like a native host's launch intent.
 */
const launchUrl = typeof location !== 'undefined' && typeof location.href === 'string' ? location.href : null;

/** @returns {boolean} */
function canOpenWindows() {
  return typeof window !== 'undefined' && typeof window.open === 'function';
}

/** @implements {HybridLinkingHost} */
class WebLinkingHost {
  /** @param {ModStatusTable} status */
  constructor(status) {
    this.status = status;
    /** @type {string | null} */
    this.pending = launchUrl;
  }

  /** @param {string} url */
  openUrl(url) {
    if (!canOpenWindows()) throw Object.assign(new Error('window.open is unavailable'), { code: this.status.Unsupported });
    try {
      window.open(url, '_blank', 'noopener,noreferrer');
    } catch (err) {
      throw Object.assign(new Error(err instanceof Error ? err.message : 'window.open failed'), { code: this.status.Unsupported });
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
}

/** @type {import('../ts/linking_hybrid.generated.ts').CreateLinkingHost} */
export const createLinkingHost = (_events, status) => new WebLinkingHost(status);
