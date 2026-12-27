import assert from 'node:assert/strict';
import test from 'node:test';
import {
  NvDateTextMode,
  NvDateTextElement,
  applyNvDateTextProps,
  createNvDateText,
  formatDateText,
  formatDateTextTooltip,
  formatIso8601Utc,
  isDateTextTimeVarying,
  utcComponents,
} from '../index.ts';

class FakeNode {
  readonly tagName: string;
  readonly attrs = new Map<string, string>();
  readonly children: FakeNode[] = [];
  readonly style: Record<string, string> = {};
  textContent = '';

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
  appendChild<T extends FakeNode>(child: T): T {
    this.children.push(child);
    return child;
  }
}

test('formatDateText and utcComponents match Rust nativeview-date-text across all 6 modes', () => {
  assert.equal(
    formatDateText({
      startEpochS: 1000,
      targetEpochS: 1095,
      mode: NvDateTextMode.BOUNDED_COUNTDOWN,
      fallback: '--',
      nowEpochS: 1030,
    }),
    '1:05',
  );
  assert.equal(
    formatDateText({
      startEpochS: 1000,
      targetEpochS: 1095,
      mode: 'bounded-countdown',
      fallback: '--',
      nowEpochS: 2000,
    }),
    '0:00',
  );
  assert.equal(
    formatDateText({ startEpochS: 1000, mode: NvDateTextMode.TIMER, nowEpochS: 4665 }),
    '1:01:05',
  );
  assert.equal(
    formatDateText({ targetEpochS: 9100, mode: NvDateTextMode.RELATIVE, nowEpochS: 1000 }),
    '2h 15m',
  );
  assert.equal(
    formatDateText({ targetEpochS: 1300, mode: NvDateTextMode.OFFSET, nowEpochS: 1000 }),
    '+5m',
  );
  assert.equal(
    formatDateText({ targetEpochS: 1000, mode: NvDateTextMode.OFFSET, nowEpochS: 1000 }),
    'now',
  );
  assert.equal(
    formatDateText({ targetEpochS: 1_709_215_509, mode: NvDateTextMode.TIME }),
    '14:05',
  );
  assert.equal(
    formatDateText({ targetEpochS: 1_709_215_509, mode: NvDateTextMode.DATE }),
    '2024-02-29',
  );
  assert.equal(formatIso8601Utc(1_709_215_509), '2024-02-29T14:05:09Z');
  assert.equal(formatIso8601Utc(-1), '1969-12-31T23:59:59Z');
  assert.deepEqual(utcComponents(-1), {
    year: 1969n,
    month: 12,
    day: 31,
    hour: 23,
    minute: 59,
    second: 59,
  });
  assert.equal(isDateTextTimeVarying({ targetEpochS: 1_709_215_509, mode: 'date' }), false);
  assert.equal(isDateTextTimeVarying({ targetEpochS: 1095, mode: 'bounded-countdown' }), true);

  // Natural relative timestamps, timezone formatting, and exact local + UTC hover tooltips.
  const now = 1_781_526_600; // 2026-06-15T12:30:00Z
  assert.equal(
    formatDateText({ targetEpochS: now, mode: 'relative', relativeStyle: 'natural', nowEpochS: now }),
    'just now',
  );
  assert.equal(
    formatDateText({ targetEpochS: now - 45, mode: 'relative', relativeStyle: 'natural', nowEpochS: now }),
    'just now',
  );
  assert.equal(
    formatDateText({ targetEpochS: now - 240, mode: 'relative', relativeStyle: 'natural', nowEpochS: now }),
    '4m ago',
  );
  assert.equal(
    formatDateText({ targetEpochS: now + 300, mode: 'relative', relativeStyle: 'natural', nowEpochS: now }),
    'in 5m',
  );
  assert.equal(
    formatDateText({ targetEpochS: now - 18 * 3_600, mode: 'relative', relativeStyle: 'natural', timeZone: 'UTC', nowEpochS: now }),
    'yesterday',
  );
  assert.equal(
    formatDateText({ targetEpochS: now + 18 * 3_600, mode: 'relative', relativeStyle: 'natural', timeZone: 'UTC', nowEpochS: now }),
    'tomorrow',
  );
  assert.equal(
    formatDateText({ targetEpochS: now - 90 * 86_400, mode: 'relative', relativeStyle: 'natural', timeZone: 'UTC', nowEpochS: now }),
    'Mar 17',
  );
  assert.equal(
    formatDateText({ targetEpochS: now - 400 * 86_400, mode: 'relative', relativeStyle: 'natural', timeZone: 'UTC', nowEpochS: now }),
    'May 11, 2025',
  );
  assert.equal(
    formatDateText({ targetEpochS: 1_709_249_400, mode: 'date', timeZone: 'Europe/Berlin' }),
    '2024-03-01',
  );
  assert.equal(
    formatDateText({ targetEpochS: 1_709_249_400, mode: 'time', timeZone: 'Europe/Berlin' }),
    '00:30',
  );
});

test('NvDateTextElement renders semantic <time> and supports epoch-ms and React wrapper', () => {
  const prevDoc = (globalThis as unknown as { document?: unknown }).document;
  (globalThis as unknown as { document: unknown }).document = {
    createElement: (tag: string) => new FakeNode(tag),
  };
  try {
    const el = new NvDateTextElement();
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
    applyNvDateTextProps(el, {
      startEpochMs: 1_000_000,
      targetEpochMs: 1_095_000,
      mode: 'bounded-countdown',
      fallback: '0:00',
      nowEpochS: 1030,
    });
    assert.equal(hostAttrs.get('data-nv-date-mode'), 'bounded-countdown');
    assert.equal(hostChildren.length, 1);
    assert.equal(hostChildren[0].tagName, 'time');
    assert.equal(hostChildren[0].textContent, '1:05');
    assert.equal(hostChildren[0].getAttribute('datetime'), formatIso8601Utc(1095));

    // React wrapper wires ref & effects cleanly.
    const effects: Array<() => void | (() => void)> = [];
    let lastType = '';
    const NvDateText = createNvDateText({
      createElement: (type, props) => {
        lastType = type;
        if (props && typeof props.ref === 'object' && props.ref !== null) {
          (props.ref as { current: NvDateTextElement | null }).current = el;
        }
        return { type, props };
      },
      useEffect: (fn) => effects.push(fn),
      useRef: <T,>(initial: T) => ({ current: initial }),
    });
    NvDateText({ targetEpochS: 1_709_215_509, mode: 'date' });
    assert.equal(lastType, 'nv-date-text');
    for (const eff of effects) eff();
    assert.equal(hostChildren[0].textContent, '2024-02-29');
    el.disconnectedCallback();
  } finally {
    if (prevDoc === undefined) {
      delete (globalThis as unknown as { document?: unknown }).document;
    } else {
      (globalThis as unknown as { document: unknown }).document = prevDoc;
    }
  }
});

test('BCE era preservation for 0001-01-01T00:00:00Z across Etc/GMT+2 and Etc/GMT-2', () => {
  // 0001-01-01T00:00:00Z = -62_135_596_800n
  // In Etc/GMT+2 (UTC-2): local time is 0000-12-31 22:00:00 (astronomical year 0 = 1 BC).
  // In Etc/GMT-2 (UTC+2): local time is 0001-01-01 02:00:00 (year 1 AD/CE).
  const ceStartUtc = -62_135_596_800n;
  const nowModern = 1_781_526_600n;

  assert.equal(
    formatDateText({ targetEpochS: ceStartUtc, mode: 'date', timeZone: 'Etc/GMT+2', nowEpochS: nowModern }),
    '0000-12-31',
  );
  assert.equal(
    formatDateText({ targetEpochS: ceStartUtc, mode: 'date', timeZone: 'Etc/GMT-2', nowEpochS: nowModern }),
    '0001-01-01',
  );

  const natBce = formatDateText({
    targetEpochS: ceStartUtc,
    mode: 'relative',
    relativeStyle: 'natural',
    timeZone: 'Etc/GMT+2',
    locale: 'en-US',
    nowEpochS: nowModern,
  });
  const natCe = formatDateText({
    targetEpochS: ceStartUtc,
    mode: 'relative',
    relativeStyle: 'natural',
    timeZone: 'Etc/GMT-2',
    locale: 'en-US',
    nowEpochS: nowModern,
  });
  assert.match(natBce, /Dec 31, 1 BC/, `expected BC era for local year 0, got: ${natBce}`);
  assert.ok(!/BC/.test(natCe), `expected CE date without BC era, got: ${natCe}`);

  const tipBce = formatDateTextTooltip(ceStartUtc, 'Etc/GMT+2', 'en-US');
  const tipCe = formatDateTextTooltip(ceStartUtc, 'Etc/GMT-2', 'en-US');
  assert.match(tipBce, /Dec 31, 1 BC.*22:00:00/, `expected BC tooltip for Etc/GMT+2, got: ${tipBce}`);
  assert.ok(!/BC/.test(tipCe), `expected CE tooltip for Etc/GMT-2, got: ${tipCe}`);
});
