import test from 'node:test';
import assert from 'node:assert/strict';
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

test('desktop printHtml and printPdf wait for iframe onload (never printing about:blank), skip comment <head>, and support pre-load cancel', async () => {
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

    // HTML comment containing <head> must not trap CSP inside the comment.
    const pHtml = host.printHtml('<!-- <head> --><html><head><title>T</title></head><body><script>alert(1)</script>Hi</body></html>', defaultOpts, 1);
    assert.equal(frames.length, 1);
    assert.equal(frames[0].attrs.sandbox, 'allow-modals allow-same-origin');
    assert.doesNotMatch(frames[0].attrs.sandbox, /allow-scripts/);
    assert.match(frames[0].srcdoc, /<!-- <head> --><html><head><meta http-equiv="Content-Security-Policy"/);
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
    assert.match(blobText, /^<!doctype html><html><head><meta http-equiv="Content-Security-Policy"/);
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
