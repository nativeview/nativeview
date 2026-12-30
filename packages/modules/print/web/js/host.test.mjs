import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createPrintHost } from './host.js';

const rt = {
  fail: (code, msg) => Object.assign(new Error(`${code}:${msg}`), { code }),
  fromDomError: e => e,
  InvalidArg: -4,
  Unsupported: -5,
  Cancelled: -6,
  PermissionDenied: -7,
  IoError: -8,
};

const defaultOpts = {
  jobName: 'Q4 Report',
  paperSize: 0,
  customWidthPt: 595.28,
  customHeightPt: 841.89,
  orientation: 1,
  colorMode: 0,
  duplex: 0,
  margins: { topPt: 36, rightPt: 36, bottomPt: 36, leftPt: 36 },
  copies: 1,
  printBackgrounds: true,
  pageRanges: '',
};

function makeTargetWindow() {
  const listeners = new Map();
  let printed = 0;
  return {
    get printed() { return printed; },
    addEventListener(type, fn) { listeners.set(type, fn); },
    removeEventListener(type, fn) { if (listeners.get(type) === fn) listeners.delete(type); },
    emit(type) { listeners.get(type)?.(); },
    focus() {},
    print() { printed += 1; },
  };
}

test('printCurrent injects @page CSS, handles beforeprint/afterprint, and restores title', async () => {
  const styles = [];
  const win = Object.assign(makeTargetWindow(), {
    document: {
      title: 'Original',
      head: { appendChild(el) { styles.push(el); } },
      createElement(tag) {
        return { tag, attrs: {}, textContent: '', setAttribute(k, v) { this.attrs[k] = v; }, remove() { this.removed = true; } };
      },
    },
  });
  globalThis.window = win;
  Object.defineProperty(globalThis, 'navigator', { configurable: true, value: { userAgent: 'Mozilla/5.0 (Macintosh)' } });
  const host = createPrintHost(undefined, rt);
  assert.equal(host.capabilities().canPrint, true);

  const pending = host.printCurrent(defaultOpts, 1);
  assert.equal(win.printed, 1);
  assert.equal(win.document.title, 'Q4 Report');
  assert.equal(styles.length, 1);
  assert.match(styles[0].textContent, /@page \{ size: A4 landscape;/);
  await assert.rejects(host.printCurrent(defaultOpts, 2), /-4:/);
  win.emit('beforeprint');
  win.emit('afterprint');
  const res = await pending;
  assert.equal(res.outcome, 0);
  assert.equal(styles[0].removed, true);
  assert.equal(win.document.title, 'Original');
});

test('desktop printHtml and printPdf wait for iframe onload (never printing about:blank) and support pre-load cancel', async () => {
  const frames = [];
  let revoked = 0;
  const origCreate = URL.createObjectURL;
  const origRevoke = URL.revokeObjectURL;
  URL.createObjectURL = () => 'blob:nv-desktop-pdf';
  URL.revokeObjectURL = () => { revoked += 1; };
  try {
    const win = Object.assign(makeTargetWindow(), {
      document: {
        body: { appendChild(el) { frames.push(el); } },
        createElement(tag) {
          // Real browser behavior: fresh iframe starts at about:blank with readyState === 'complete'.
          const cw = Object.assign(makeTargetWindow(), { location: { href: 'about:blank' }, document: { readyState: 'complete' } });
          return {
            tag, attrs: {}, style: {}, srcdoc: '', src: '', onload: null, onerror: null, contentWindow: cw,
            setAttribute(k, v) { this.attrs[k] = v; }, remove() { this.removed = true; },
          };
        },
      },
    });
    globalThis.window = win;
    Object.defineProperty(globalThis, 'navigator', { configurable: true, value: { userAgent: 'Mozilla/5.0 (Macintosh)' } });
    const host = createPrintHost(undefined, rt);

    const pHtml = host.printHtml('<!-- <head> --><html><head><title>T</title></head><body><script>alert(1)</script>Hi</body></html>', defaultOpts, 1);
    assert.equal(frames.length, 1);
    assert.equal(frames[0].attrs.sandbox, 'allow-modals allow-same-origin');
    assert.doesNotMatch(frames[0].attrs.sandbox, /allow-scripts/);
    assert.match(frames[0].srcdoc, /^<!doctype html><meta http-equiv="Content-Security-Policy"/);
    assert.equal(frames[0].contentWindow.printed, 0);
    // Active lock must hold while awaiting iframe.onload.
    await assert.rejects(host.printHtml('<p>dup</p>', defaultOpts, 99), /-4:/);
    frames[0].onload?.();
    assert.equal(frames[0].contentWindow.printed, 1);
    frames[0].onload?.();
    assert.equal(frames[0].contentWindow.printed, 1);
    frames[0].contentWindow.emit('afterprint');
    assert.equal((await pHtml).outcome, 0);

    // Pre-load cancel on printPdf cleans up iframe + revokes blob URL and suppresses print.
    const pCancel = host.printPdf(new TextEncoder().encode('%PDF-1.4\n%%EOF\n'), defaultOpts, 2);
    assert.equal(frames.length, 2);
    assert.equal(frames[1].contentWindow.printed, 0);
    const savedOnload = frames[1].onload;
    host.cancelActive();
    await assert.rejects(pCancel, /-6:/);
    assert.equal(frames[1].removed, true);
    assert.equal(frames[1].onload, null);
    assert.equal(revoked, 1);
    savedOnload?.();
    assert.equal(frames[1].contentWindow.printed, 0);

    // Normal PDF print completes after onload -> afterprint.
    const pPdf = host.printPdf(new TextEncoder().encode('%PDF-1.4\n%%EOF\n'), defaultOpts, 3);
    assert.equal(frames[2].contentWindow.printed, 0);
    frames[2].onload?.();
    assert.equal(frames[2].contentWindow.printed, 1);
    frames[2].contentWindow.emit('afterprint');
    assert.equal((await pPdf).outcome, 0);
    assert.equal(revoked, 2);

    await assert.rejects(host.printHtml('a'.repeat(16 * 1024 * 1024 + 8), defaultOpts, 4), /-4:/);
  } finally {
    URL.createObjectURL = origCreate;
    URL.revokeObjectURL = origRevoke;
  }
});

test('mobile printHtml and printPdf sever tab.opener, wait for load off about:blank, and invoke tab.print()', async () => {
  const opened = [];
  let blobText = '';
  const origCreate = URL.createObjectURL;
  const origRevoke = URL.revokeObjectURL;
  URL.createObjectURL = blob => { blob.text().then(t => { blobText = t; }); return 'blob:nv-test'; };
  URL.revokeObjectURL = () => {};
  try {
    let lastTab = null;
    const win = Object.assign(makeTargetWindow(), {
      open(url, target, features) {
        opened.push({ url, target, features });
        // Real browser behavior: `noopener` forces `window.open` to return `null`.
        if (String(features ?? '').includes('noopener')) return null;
        // Real browser behavior: newly opened tab starts at about:blank with readyState === 'complete'.
        const tab = Object.assign(makeTargetWindow(), {
          opener: win,
          location: { href: 'about:blank' },
          document: { readyState: 'complete' },
          close() { this.closed = true; },
        });
        lastTab = tab;
        return tab;
      },
    });
    globalThis.window = win;
    Object.defineProperty(globalThis, 'navigator', { configurable: true, value: { userAgent: 'Mozilla/5.0 (iPhone; Mobile)' } });
    const host = createPrintHost(undefined, rt);

    const p = host.printHtml('<!-- <head> --><p>Hi</p>', defaultOpts, 10);
    assert.equal(opened.length, 1);
    assert.equal(opened[0].url, 'blob:nv-test');
    assert.equal(opened[0].target, '_blank');
    assert.equal(lastTab.opener, null);
    assert.equal(lastTab.printed, 0);
    lastTab.location.href = 'blob:nv-test';
    lastTab.emit('load');
    assert.equal(lastTab.printed, 1);
    lastTab.emit('afterprint');
    assert.equal((await p).outcome, 0);
    assert.equal(lastTab.closed, true);
    assert.match(blobText, /^<!doctype html><meta http-equiv="Content-Security-Policy"/);
    assert.match(blobText, /@page \{ size: A4 landscape;/);

    await assert.rejects(host.printPdf(new Uint8Array([1, 2, 3]), defaultOpts, 11), /-4:/);
    const pdfPending = host.printPdf(new TextEncoder().encode('%PDF-1.4\n%%EOF\n'), defaultOpts, 12);
    assert.equal(lastTab.opener, null);
    assert.equal(lastTab.printed, 0);
    host.cancelActive();
    await assert.rejects(pdfPending, /-6:/);
    lastTab.emit('load');
    assert.equal(lastTab.printed, 0);
  } finally {
    URL.createObjectURL = origCreate;
    URL.revokeObjectURL = origRevoke;
  }
});

function desktop(t, document = {}) {
  const win = Object.assign(makeTargetWindow(), { document });
  const prev = globalThis.window;
  globalThis.window = win;
  t.after(() => { globalThis.window = prev; });
  Object.defineProperty(globalThis, 'navigator', { configurable: true, value: { userAgent: 'Desktop' } });
  return { win, host: createPrintHost(undefined, rt) };
}

test('invalid margins, ranges, and copy counts never present a print dialog', async t => {
  const { win, host } = desktop(t);
  for (const extra of [
    { copies: NaN }, { copies: 1.5 }, { paperSize: 4, customWidthPt: 72 },
    { margins: { ...defaultOpts.margins, topPt: 580 } },
    ...['1,,2', '1-0', '4294967296', '+1', '3-2'].map(pageRanges => ({ pageRanges })),
  ]) {
    const job = host.printCurrent({ ...defaultOpts, ...extra }, 18);
    win.emit('afterprint');
    await assert.rejects(job, { code: rt.InvalidArg });
  }
  assert.equal(win.printed, 0);
});

test('missing PDF frame window never prints the caller document', async t => {
  const frame = { style: {}, remove() {} };
  const { win, host } = desktop(t, { createElement: () => frame, body: { appendChild() {} } });
  const revoked = t.mock.method(URL, 'revokeObjectURL', () => {});
  const job = host.printPdf(new TextEncoder().encode('%PDF-1.7\n%%EOF'), defaultOpts, 1);
  frame.onload();
  win.emit('afterprint');
  await assert.rejects(job, { code: rt.IoError });
  assert.equal(win.printed, 0);
  assert.equal(revoked.mock.callCount(), 1);
});

test('iframe insertion errors release the PDF job and URL exactly once', async t => {
  const frame = { style: {}, remove() {} };
  const { win, host } = desktop(t, {
    createElement: () => frame,
    body: { appendChild() { throw new Error('insertion failed'); } },
  });
  const revoked = t.mock.method(URL, 'revokeObjectURL', () => {});
  await assert.rejects(host.printPdf(new TextEncoder().encode('%PDF-1.7\n%%EOF'), defaultOpts, 1));
  assert.equal(revoked.mock.callCount(), 1);
  assert.equal(frame.onload, null);
  const retry = host.printCurrent(defaultOpts, 2);
  win.emit('afterprint');
  assert.equal((await retry).outcome, 0);
});

test('invalid PDF version headers are rejected before creating a blob', async t => {
  const { host } = desktop(t);
  await assert.rejects(host.printPdf(new TextEncoder().encode('%PDF-bad\n'), defaultOpts, 4), { code: rt.InvalidArg });
});

test('print CSS preserves positive fractional content area', async t => {
  let css = '';
  const { win, host } = desktop(t, {
    createElement: () => ({ setAttribute() {} }),
    head: { appendChild(el) { css = el.textContent; } },
  });
  const job = host.printCurrent({ ...defaultOpts, paperSize: 4, customWidthPt: 72, customHeightPt: 100,
    margins: { ...defaultOpts.margins, topPt: 35.999 } }, 1);
  win.emit('afterprint');
  await job;
  assert.match(css, /35\.999pt/);
});

/** A phone whose print tab the test drives. `document` is the page's own document. */
function phone(t, document) {
  const blobs = [];
  const tabs = [];
  t.mock.timers.enable({ apis: ['setInterval'] });
  t.mock.method(URL, 'createObjectURL', blob => `blob:nv-${blobs.push(blob)}`);
  const revoked = t.mock.method(URL, 'revokeObjectURL', () => {});
  const { win, host } = desktop(t, document);
  win.open = () => {
    const tab = Object.assign(makeTargetWindow(), {
      closed: false, location: { href: 'about:blank' }, document: { readyState: 'complete' }, close() { this.closed = true; },
    });
    tabs.push(tab);
    return tab;
  };
  Object.defineProperty(globalThis, 'navigator', { configurable: true, value: { userAgent: 'iPhone' } });
  return { win, host, blobs, tabs, revoked };
}

/** The markup a print tab gets for `html`. */
async function tabMarkup(t, html, document) {
  const { host, blobs } = phone(t, document);
  const job = host.printHtml(html, defaultOpts, 1);
  const markup = await blobs[0].text();
  host.cancelActive();
  await assert.rejects(job, { code: rt.Cancelled });
  return markup;
}

const POLICY_FIRST = /^<!doctype html><meta http-equiv="Content-Security-Policy" content="[^"]*script-src 'none'[^"]*">/;

for (const [name, html] of [
  ['an abruptly closed comment', '<!--><script>steal()</script><!-- --><head></head>'],
  ['a comment closed after a dash', '<!---><script>steal()</script><!-- --><head></head>'],
  ['a comment closed with a bang', '<!-- --!><script>steal()</script><!-- --><head></head>'],
  ['a complete document', '<!DOCTYPE html><html lang="de"><head><title>T</title></head><body><script>steal()</script></body></html>'],
  ['a > in an attribute', '<html data-x="><head>"><script>steal()</script>'],
  ['a head inside a script', '<script>"<head>"; steal()</script>'],
]) {
  test(`the policy comes before everything the caller wrote: ${name}`, async t => {
    const markup = await tabMarkup(t, html);
    assert.match(markup, POLICY_FIRST);
    assert.ok(markup.endsWith(html), 'the caller\'s markup is untouched');
    assert.equal(markup.slice(0, -html.length).includes('<script'), false);
  });
}

test('a document of comments is prepared in linear time', t => {
  const { host } = phone(t);
  const print = count => {
    const html = '<!-- x -->'.repeat(count) + '<p>Hi</p>';
    const start = performance.now();
    host.printHtml(html, defaultOpts, 1).catch(() => {});
    host.cancelActive();
    return performance.now() - start;
  };
  print(24);
  assert.ok(print(200) < 50);
  assert.ok(print(100_000) < 1_000);
});

test('relative URLs resolve against the page, not against the blob', async t => {
  const markup = await tabMarkup(t, '<img src="logo.png">', { baseURI: 'https://app.example/a/?q="><script>x</script>&b=1' });
  assert.match(markup, POLICY_FIRST);
  assert.ok(markup.includes('<base href="https://app.example/a/?q=&quot;>&lt;script>x&lt;/script>&amp;b=1"><style'), markup);
});

test('a document that brings its own base URL keeps it', async t => {
  const own = globalThis.DOMParser;
  t.after(() => { globalThis.DOMParser = own; });
  const page = { baseURI: 'https://app.example/a/' };
  for (const [href, expected] of [
    ['https://cdn.example/x/', 'https://cdn.example/x/'],
    ['/files/', 'https://app.example/files/'],
    [undefined, page.baseURI],
    ['javascript:alert(1)', page.baseURI],
    ['data:text/html,x', page.baseURI],
    ['https://[', page.baseURI],
  ]) {
    await t.test(String(href), async t => {
      const { win, host, blobs } = phone(t, page);
      const base = href === undefined ? null : { getAttribute: () => href };
      win.DOMParser = class { parseFromString() { return { querySelector: () => base }; } };
      const job = host.printHtml('<base href="…"><img src="logo.png">', defaultOpts, 1);
      assert.ok((await blobs[0].text()).includes(`<base href="${expected}"><style`));
      host.cancelActive();
      await assert.rejects(job, { code: rt.Cancelled });
    });
  }
});

for (const [name, start] of [
  ['before it loads', () => {}],
  ['while its print dialog is open', tab => { tab.location.href = 'blob:nv-1'; tab.emit('load'); }],
]) {
  for (const print of ['printHtml', 'printPdf']) {
    test(`${print}: closing the print tab ${name} cancels the job and frees the next one`, async t => {
      const { host, tabs, revoked } = phone(t);
      const payload = print === 'printHtml' ? '<p>Hi</p>' : new TextEncoder().encode('%PDF-1.4\n%%EOF');
      const job = host[print](payload, defaultOpts, 1);
      start(tabs[0]);
      const printed = tabs[0].printed;
      t.mock.timers.tick(1000);
      await assert.rejects(host[print](payload, defaultOpts, 2), { code: rt.InvalidArg }, 'an open tab keeps the job');

      tabs[0].closed = true;
      t.mock.timers.tick(1000);
      await assert.rejects(job, { code: rt.Cancelled });
      assert.equal(revoked.mock.callCount(), 1);
      tabs[0].emit('load');
      t.mock.timers.tick(1000);
      assert.equal(tabs[0].printed, printed);

      // The stopped job's timer must not touch the next one, even under the same id.
      const next = host[print](payload, defaultOpts, 1);
      t.mock.timers.tick(1000);
      tabs[1].emit('load');
      tabs[1].emit('afterprint');
      assert.equal((await next).outcome, 0);
      assert.equal(revoked.mock.callCount(), 2);
    });
  }
}

const vectors = readFileSync(new URL('../../tests/fixtures/validation.tsv', import.meta.url), 'utf8')
  .split('\n').filter(line => line && !line.startsWith('#')).map(line => line.split('\t'));

/** @param {string} kind @param {string} input */
function submit(host, kind, input) {
  const text = input.replace(/\\u\{([0-9A-F]+)\}/g, (_, hex) => String.fromCodePoint(parseInt(hex, 16)));
  if (kind === 'pdf') return host.printPdf(new TextEncoder().encode(text), defaultOpts, 1);
  if (kind === 'html') return host.printHtml(text, defaultOpts, 1);
  if (kind === 'ranges') return host.printCurrent({ ...defaultOpts, pageRanges: text }, 1);
  const [copies, paperSize, customWidthPt, customHeightPt, orientation, topPt, rightPt, bottomPt, leftPt] =
    text.split(' ').map(n => Number(n.replace('inf', 'Infinity')));
  return host.printCurrent({
    ...defaultOpts, copies, paperSize, customWidthPt, customHeightPt, orientation,
    margins: { topPt, rightPt, bottomPt, leftPt },
  }, 1);
}

test('the shared validation vectors hold', async t => {
  assert.ok(vectors.length > 90);
  const { win, host } = phone(t);
  for (const [kind, input, expected] of vectors) {
    const job = submit(host, kind, input);
    host.cancelActive();
    const code = await job.then(() => 0, error => error.code);
    assert.equal(code, expected === 'ok' ? rt.Cancelled : rt.InvalidArg, `${kind} ${input}`);
  }
  assert.equal(win.printed, vectors.filter(([kind, , expected]) => expected === 'ok' && !['pdf', 'html'].includes(kind)).length);
});
