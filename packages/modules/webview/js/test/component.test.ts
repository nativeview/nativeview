import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  createNvWebViewComponent,
  defineNvWebViewElement,
  NvWebViewElement,
  WEBVIEW_BIND_EVENT,
  WEBVIEW_INITIAL_URL_ATTR,
  WEBVIEW_SESSION_ATTR,
} from '../index.ts';

class FakeIframeElement {
  readonly attrs = new Map<string, string>();
  readonly style: Record<string, string> = {};
  dispatchedEvents: string[] = [];

  setAttribute(name: string, value: string): void {
    this.attrs.set(name, value);
  }
  getAttribute(name: string): string | null {
    return this.attrs.get(name) ?? null;
  }
  removeAttribute(name: string): void {
    this.attrs.delete(name);
  }
  dispatchEvent(ev: Event): boolean {
    this.dispatchedEvents.push(ev.type);
    return true;
  }
}

test('NvWebViewElement mounts sandboxed light-DOM <iframe> and dispatches nvwebview', () => {
  const created: FakeIframeElement[] = [];
  const prevDoc = globalThis.document;
  (globalThis as unknown as { document: unknown }).document = {
    createElement(tag: string) {
      assert.equal(tag, 'iframe');
      const frame = new FakeIframeElement();
      created.push(frame);
      return frame;
    },
  };
  try {
    const el = new NvWebViewElement();
    (el as unknown as { appendChild: (c: unknown) => unknown }).appendChild = (c) => c;

    el.connectedCallback();
    assert.equal(created.length, 1);
    const frame = created[0]!;
    assert.equal(frame.getAttribute('sandbox'), 'allow-scripts allow-forms');
    assert.equal(frame.getAttribute('referrerpolicy'), 'no-referrer');
    assert.equal(frame.getAttribute(WEBVIEW_SESSION_ATTR), '0');
    assert.deepEqual(frame.dispatchedEvents, [WEBVIEW_BIND_EVENT]);

    el.attributeChangedCallback('session-id', null, '19');
    el.attributeChangedCallback('scrollable', null, 'false');
    el.attributeChangedCallback('initial-url', null, 'https://example.com');

    assert.equal(el.sessionId, 19);
    assert.equal(el.scrollable, false);
    assert.equal(el.initialUrl, 'https://example.com');
    assert.equal(frame.getAttribute(WEBVIEW_SESSION_ATTR), '19');
    assert.equal(frame.style.overflow, 'hidden');
    assert.equal(frame.getAttribute(WEBVIEW_INITIAL_URL_ATTR), 'https://example.com');

    el.disconnectedCallback();
    assert.equal(frame.getAttribute(WEBVIEW_SESSION_ATTR), '0');
  } finally {
    (globalThis as unknown as { document: unknown }).document = prevDoc;
  }
});

test('createNvWebViewComponent produces typed React element descriptors', () => {
  assert.equal(defineNvWebViewElement('nv-webview'), NvWebViewElement);
  const NvWebView = createNvWebViewComponent((type, props, ...children) => ({
    type,
    props: { ...(props ?? {}), children },
  }));
  const el = NvWebView({
    sessionId: 5,
    scrollable: false,
    initialUrl: 'https://example.com',
    className: 'browser',
  });
  assert.equal(el.type, 'nv-webview');
  assert.equal(el.props['session-id'], '5');
  assert.equal(el.props['scrollable'], 'false');
  assert.equal(el.props['initial-url'], 'https://example.com');
  assert.equal(el.props['className'], 'browser');
});
