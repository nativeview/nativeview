// @ts-check
/**
 * Iframe content adoption and sandbox / `credentialless` policy helpers for `host.js`.
 */

import { DEFAULT_SANDBOX_ATTR } from './policy.js';

/**
 * @typedef {{ kind: 'srcdoc' | 'src', value: string }} IframeContent
 */

/**
 * @typedef {{ javascriptEnabled: boolean, ephemeral: boolean }} IframePolicyOptions
 */

/**
 * Reads an iframe's initial SSR content once (`srcdoc` wins over `src`, as in HTML).
 * @param {HTMLIFrameElement} iframe
 * @returns {IframeContent | null}
 */
export function adoptedContent(iframe) {
  const srcdoc = iframe.getAttribute('srcdoc');
  if (srcdoc !== null) return { kind: 'srcdoc', value: srcdoc };
  const src = iframe.getAttribute('src');
  if (src !== null) return { kind: 'src', value: src };
  return null;
}

/**
 * Applies `desired` to `iframe` unless it already displays it (adopting SSR markup without reload).
 * @param {HTMLIFrameElement} iframe
 * @param {IframeContent | null} written
 * @param {IframeContent} desired
 * @returns {{ changed: boolean, written: IframeContent }}
 */
export function applyIframeContent(iframe, written, desired) {
  const current = written ?? adoptedContent(iframe);
  const changed = !current || current.kind !== desired.kind || current.value !== desired.value;
  if (changed) {
    if (desired.kind === 'srcdoc') {
      iframe.setAttribute('srcdoc', desired.value);
    } else {
      if (current?.kind === 'srcdoc') iframe.removeAttribute('srcdoc');
      iframe.setAttribute('src', desired.value);
    }
  }
  return { changed, written: desired };
}

/**
 * Applies per-session `sandbox`, `referrerpolicy`, and `credentialless` attributes to `iframe`.
 *
 * Never grants `allow-same-origin`; strips `allow-scripts` when `javascriptEnabled` is `false`;
 * sets `credentialless=""` for `ephemeral` sessions and removes it for non-ephemeral sessions.
 * @param {HTMLIFrameElement} iframe
 * @param {IframePolicyOptions} opts
 */
export function applyIframePolicy(iframe, opts) {
  const sandbox = opts.javascriptEnabled ? DEFAULT_SANDBOX_ATTR : 'allow-forms';
  if (iframe.getAttribute('sandbox') !== sandbox) {
    iframe.setAttribute('sandbox', sandbox);
  }
  if (iframe.getAttribute('referrerpolicy') !== 'no-referrer') {
    iframe.setAttribute('referrerpolicy', 'no-referrer');
  }
  if (opts.ephemeral) {
    if (iframe.getAttribute('credentialless') === null) {
      iframe.setAttribute('credentialless', '');
    }
  } else if (iframe.getAttribute('credentialless') !== null) {
    iframe.removeAttribute('credentialless');
  }
}

/**
 * Restores default safe sandbox policy and clears `credentialless` when detaching or switching an
 * iframe to a session-less (`session_id = 0`) state.
 * @param {HTMLIFrameElement} iframe
 */
export function resetIframePolicy(iframe) {
  if (iframe.getAttribute('sandbox') !== DEFAULT_SANDBOX_ATTR) {
    iframe.setAttribute('sandbox', DEFAULT_SANDBOX_ATTR);
  }
  if (iframe.getAttribute('referrerpolicy') !== 'no-referrer') {
    iframe.setAttribute('referrerpolicy', 'no-referrer');
  }
  if (iframe.getAttribute('credentialless') !== null) {
    iframe.removeAttribute('credentialless');
  }
}

/** Marker the generated glue calls so `wasm-bindgen` ships this module beside `host.js`. */
export function nvHostModule() {}
