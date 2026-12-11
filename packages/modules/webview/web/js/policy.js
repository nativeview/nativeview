// @ts-check
/**
 * WebView URL, data-partition, and message-size policy helpers shared by `host.js` and `frame.js`.
 */

import { NvWebviewPolicy } from './nv_webview_policy.generated.js';

/** DOM event dispatched by `WebViewWebSystem` on `<iframe>` elements to (re)bind them. */
export const WEBVIEW_BIND_EVENT = 'nvwebview';
/** DOM attribute naming an `<iframe>` element's session id. */
export const WEBVIEW_SESSION_ATTR = 'data-nv-webview-session';
/** DOM attribute carrying a validated initial URL for a session-less `<iframe>`. */
export const WEBVIEW_INITIAL_URL_ATTR = 'data-nv-webview-initial-url';
/** Default iframe sandbox attribute (never grants `allow-same-origin`). */
export const DEFAULT_SANDBOX_ATTR = 'allow-scripts allow-forms';

/**
 * Clamps `s` to at most `maxBytes` UTF-8 bytes without splitting a surrogate pair.
 * @param {string} s
 * @param {number} maxBytes
 */
export function clampMessageBody(s, maxBytes = NvWebviewPolicy.webviewMaxMessageBytes) {
  let bytes = 0;
  for (let i = 0; i < s.length; i += 1) {
    const c = s.charCodeAt(i);
    let step = 3;
    let units = 1;
    if (c <= 0x7f) {
      step = 1;
    } else if (c <= 0x7ff) {
      step = 2;
    } else if (c >= 0xd800 && c <= 0xdbff && i + 1 < s.length) {
      const next = s.charCodeAt(i + 1);
      if (next >= 0xdc00 && next <= 0xdfff) {
        step = 4;
        units = 2;
      }
    }
    if (bytes + step > maxBytes) return s.slice(0, i);
    bytes += step;
    if (units === 2) i += 1;
  }
  return s;
}

/** @param {string} rest */
function hasValidAuthority(rest) {
  const slash = rest.search(/[/?#]/);
  const auth = slash === -1 ? rest : rest.slice(0, slash);
  return auth.length > 0 && !auth.includes(' ');
}

/**
 * Mirrors `nativeview_webview::policy::validate_webview_url`.
 * @param {string} url
 * @param {(s: string) => number} utf8ByteLen
 * @returns {string | null}
 */
export function validateWebViewUrl(url, utf8ByteLen) {
  if (utf8ByteLen(url) > NvWebviewPolicy.webviewMaxUrlBytes) return null;
  let i = 0;
  while (i < url.length && url.charCodeAt(i) === 0x20) i += 1;
  const trimmed = i === 0 ? url : url.slice(i);
  if (trimmed.length === 0) return null;
  for (let j = 0; j < trimmed.length; j += 1) {
    const c = trimmed.charCodeAt(j);
    if (c < 0x20 || c === 0x7f) return null;
  }
  if (trimmed.startsWith('//')) return null;
  const lower = trimmed.toLowerCase();
  if (lower.startsWith('https://')) {
    return hasValidAuthority(trimmed.slice(8)) ? trimmed : null;
  }
  if (lower.startsWith('http://')) {
    return hasValidAuthority(trimmed.slice(7)) ? trimmed : null;
  }
  if (lower === 'about:blank') return trimmed;
  return null;
}

/**
 * Mirrors `nativeview_webview::policy::validate_data_partition`:
 * `1..=NvWebviewPolicy.webviewMaxDataPartitionBytes` ASCII `[A-Za-z0-9._-]`,
 * never `"."` and never containing `".."`.
 * @param {string} partition
 * @returns {string | null}
 */
export function validateDataPartition(partition) {
  if (
    typeof partition !== 'string' ||
    partition.length === 0 ||
    partition.length > NvWebviewPolicy.webviewMaxDataPartitionBytes ||
    partition === '.' ||
    partition.includes('..') ||
    !/^[A-Za-z0-9._-]+$/.test(partition)
  ) {
    return null;
  }
  return partition;
}

/** Marker the generated glue calls so `wasm-bindgen` ships this module beside `host.js`. */
export function nvHostModule() {}
