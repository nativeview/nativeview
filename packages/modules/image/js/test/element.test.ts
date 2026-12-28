import assert from 'node:assert/strict';
import test from 'node:test';
import {
  NvImageElement,
  NvImageFit,
  NvImageSampling,
  applyNvImageProps,
  createNvImage,
  imageFitCss,
  imageSamplingCss,
  resolveImageUrl,
  sanitizeSrcset,
  sniffImageMime,
  validatePlaceholderUrl,
} from '../index.ts';

class FakeNode {
  readonly tagName: string;
  readonly attrs = new Map<string, string>();
  readonly style: Record<string, string> = {};

  constructor(tagName: string) {
    this.tagName = tagName;
  }

  setAttribute(name: string, value: string): void {
    this.attrs.set(name, value);
  }
  getAttribute(name: string): string | null {
    return this.attrs.get(name) ?? null;
  }
  removeAttribute(name: string): void {
    this.attrs.delete(name);
  }
}

test('resolveImageUrl, framing CSS helpers, and MIME sniffing', () => {
  assert.equal(resolveImageUrl('asset://images/hero.png'), 'assets/images/hero.png');
  assert.equal(resolveImageUrl('asset://../secret.png'), null);
  assert.equal(resolveImageUrl('javascript:alert(1)'), null);
  assert.equal(resolveImageUrl('https://example.com/a.png'), 'https://example.com/a.png');
  assert.equal(resolveImageUrl('data:image/png;base64,AA=='), 'data:image/png;base64,AA==');

  assert.equal(imageFitCss(NvImageFit.CONTAIN), 'contain');
  assert.equal(imageFitCss(NvImageFit.SCALE_DOWN), 'scale-down');
  assert.equal(imageSamplingCss(NvImageSampling.NEAREST), 'pixelated');
  assert.equal(imageSamplingCss(NvImageSampling.AUTO), 'auto');

  assert.equal(sniffImageMime(new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])), 'image/png');
  assert.equal(sniffImageMime(new Uint8Array([0xff, 0xd8, 0xff, 0xe0])), 'image/jpeg');

  // Parity with Rust `sanitize_srcset_with` & `validate_placeholder_uri`:
  assert.equal(
    sanitizeSrcset('/lo.webp .5x, /b.webp 1.175x, /mid.webp 1.234x, /hi.webp 1.50x, /ret.webp 2.00x'),
    '/lo.webp 0.5x, /b.webp 1.17x, /mid.webp 1.23x, /hi.webp 1.5x, /ret.webp 2x',
  );
  assert.equal(sanitizeSrcset('/w400.webp 0400w, /dup.webp 400w, /mixed.webp 2x, /w800.webp 800w'), '/w400.webp 400w, /w800.webp 800w');
  assert.equal(
    sanitizeSrcset('javascript:alert(1) 400w, data:image/png;base64,AA== 1x, /ok.webp 2x'),
    'data:image/png;base64,AA== 1x, /ok.webp 2x',
  );
  assert.equal(validatePlaceholderUrl('data:image/svg+xml;base64,AA=='), null);
  const largeData = `data:image/png;base64,${'AAAA'.repeat(20_000)}`;
  assert.equal(validatePlaceholderUrl(largeData), largeData);
});

test('NvImageElement renders <img> with fit/sampling/alt and supports React wrapper', () => {
  const prevDoc = (globalThis as unknown as { document?: unknown }).document;
  (globalThis as unknown as { document: unknown }).document = {
    createElement: (tag: string) => new FakeNode(tag),
  };
  try {
    const el = new NvImageElement();
    const hostAttrs = new Map<string, string>();
    const hostChildren: FakeNode[] = [];
    Object.assign(el, {
      style: {},
      setAttribute: (k: string, v: string) => hostAttrs.set(k, v),
      removeAttribute: (k: string) => hostAttrs.delete(k),
      appendChild: (c: FakeNode) => {
        hostChildren.push(c);
        return c;
      },
    });
    el.connectedCallback();
    applyNvImageProps(el, {
      src: 'asset://icons/logo.png',
      alt: 'Brand logo',
      fit: 'contain',
      sampling: 'nearest',
      positionX: 0.25,
      positionY: 0.75,
    });
    assert.equal(hostAttrs.get('data-nv-image-fit'), 'contain');
    assert.equal(hostChildren.length, 1);
    const img = hostChildren[0];
    assert.equal(img.tagName, 'img');
    assert.equal(img.getAttribute('src'), 'assets/icons/logo.png');
    assert.equal(img.getAttribute('alt'), 'Brand logo');
    assert.equal(img.style.objectFit, 'contain');
    assert.equal(img.style.objectPosition, '25% 75%');
    assert.equal(img.style.imageRendering, 'pixelated');

    const effects: Array<() => void | (() => void)> = [];
    let lastType = '';
    const NvImage = createNvImage({
      createElement: (type, props) => {
        lastType = type;
        if (props && typeof props.ref === 'object' && props.ref !== null) {
          (props.ref as { current: NvImageElement | null }).current = el;
        }
        return { type, props };
      },
      useEffect: (fn) => effects.push(fn),
      useRef: <T,>(initial: T) => ({ current: initial }),
    });
    NvImage({ src: 'https://example.com/photo.webp', fit: NvImageFit.COVER, alt: 'Photo' });
    assert.equal(lastType, 'nv-image');
    for (const eff of effects) eff();
    assert.equal(img.getAttribute('src'), 'https://example.com/photo.webp');
    assert.equal(img.getAttribute('alt'), 'Photo');
    assert.equal(img.style.objectFit, 'cover');
    el.disconnectedCallback();
  } finally {
    if (prevDoc === undefined) {
      delete (globalThis as unknown as { document?: unknown }).document;
    } else {
      (globalThis as unknown as { document: unknown }).document = prevDoc;
    }
  }
});
