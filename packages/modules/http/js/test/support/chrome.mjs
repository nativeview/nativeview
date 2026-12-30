/** Runs the built module in a page of the installed Chrome. */
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { stripTypeScriptTypes } from 'node:module';
import { fileURLToPath } from 'node:url';
import { CdpClient, createPageTarget, navigateAndWait } from '../../../../../../scripts/e2e/chrome_cdp.mjs';
import {
  connectFirstPage,
  evalJs,
  findChromeBinary,
  launchHeadlessChrome,
  stopChrome,
} from '../../../../../../hosts/web-shell/e2e/cdp.mjs';

const HTTP_DIR = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..');
const REPO_ROOT = path.resolve(HTTP_DIR, '../../..');
const HOST_TS_DIR = path.join(REPO_ROOT, 'packages/core/host-ts/src');
const HTTP_WASM =
  process.env.NV_HTTP_WASM ||
  path.join(REPO_ROOT, 'target/wasm32-unknown-unknown/debug/nativeview_http.wasm');

function resolveTsFile(baseDir, reqRel) {
  const clean = reqRel.replace(/\.js$/, '');
  const candidates = [
    path.join(baseDir, `${clean}.ts`),
    path.join(baseDir, clean, 'index.ts'),
    path.join(baseDir, reqRel),
  ];
  return candidates.find((p) => fs.existsSync(p) && fs.statSync(p).isFile()) || null;
}

/** The types are stripped, and imports that a bundler would resolve lead to this server. */
function transpiled(filePath) {
  return stripTypeScriptTypes(fs.readFileSync(filePath, 'utf8'), { mode: 'strip' })
    .replaceAll("'@nativeview/http/sw'", "'/http/js/sw.js'")
    .replaceAll("'@nativeview/host'", "'/host/index.js'")
    .replaceAll('"@nativeview/host"', '"/host/index.js"')
    .replaceAll("'../web/ts/http_hybrid.generated.ts'", "'/http/web/ts/http_hybrid.generated.js'")
    .replaceAll("'./router.ts'", "'/http/js/router.js'")
    .replaceAll("'./convert.ts'", "'/http/js/convert.js'");
}

/** Source of the script behind `pathname`, or `undefined` when it is none of the module's scripts. */
function script(pathname) {
  const below = (prefix) => (pathname.startsWith(prefix) ? pathname.slice(prefix.length) : null);
  const plain = below('/http/web/js/');
  if (plain !== null) {
    const file = path.join(HTTP_DIR, 'web/js', plain);
    return fs.existsSync(file) ? fs.readFileSync(file, 'utf8') : undefined;
  }
  const [dir, rest] =
    below('/http/web/ts/') !== null ? [path.join(HTTP_DIR, 'web/ts'), below('/http/web/ts/')]
      : below('/http/js/') !== null ? [path.join(HTTP_DIR, 'js'), below('/http/js/')]
        : below('/host/') !== null ? [HOST_TS_DIR, below('/host/')]
          : [null, null];
  const file = dir === null ? null : resolveTsFile(dir, rest);
  return file === null ? undefined : transpiled(file);
}

/**
 * Answers requests for the page `html`, the module and its scripts. Returns `false` for others.
 * @param {string} pathname
 * @param {import('node:http').ServerResponse} res
 * @param {string} html
 */
export function serveModule(pathname, res, html) {
  if (pathname === '/') {
    res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' }).end(html);
    return true;
  }
  if (pathname === '/http.wasm') {
    res.writeHead(200, { 'Content-Type': 'application/wasm', 'Cache-Control': 'no-store' });
    fs.createReadStream(HTTP_WASM).pipe(res);
    return true;
  }
  const source = script(pathname);
  if (source === undefined) return false;
  res.writeHead(200, { 'Content-Type': 'application/javascript; charset=utf-8' }).end(source);
  return true;
}

/** Path of the Chrome to test with, or `null` after skipping `t` because something is missing. */
export function chromeFor(t) {
  if (!fs.existsSync(HTTP_WASM)) {
    t.skip(`WASM module missing: ${HTTP_WASM}`);
    return null;
  }
  try {
    return findChromeBinary();
  } catch {
    t.skip('Chrome binary not available');
    return null;
  }
}

/**
 * Opens `url` and calls `use` once the page has set `window.__harnessReady`. Fails when the page
 * throws anything that it does not catch.
 * @param {string} chromeBin
 * @param {string} url
 * @param {(page: { run: (expression: string) => Promise<any>, open: (url: string) => Promise<void>, cdp: any, newTab: () => Promise<object> }) => Promise<void>} use
 * @param {string[]} [chromeArgs]
 */
export async function withPage(chromeBin, url, use, chromeArgs = []) {
  let chrome;
  const clients = [];
  const pageErrors = [];
  const connect = async (cdp) => {
    clients.push(cdp);
    cdp.on('Runtime.exceptionThrown', (p) =>
      pageErrors.push(p.exceptionDetails?.exception?.description || p.exceptionDetails?.text || 'exception'),
    );
    await cdp.send('Page.enable');
    await cdp.send('Runtime.enable');
    const run = (expression) => evalJs(cdp, expression);
    const open = async (target) => {
      await navigateAndWait(cdp, target);
      const deadline = Date.now() + 10_000;
      while (!(await run('Boolean(window.__harnessReady)').catch(() => false))) {
        assert.ok(Date.now() < deadline, `the page did not start: ${pageErrors.join('\n')}`);
        await new Promise((r) => setTimeout(r, 25));
      }
    };
    return { run, open, cdp };
  };
  try {
    chrome = await launchHeadlessChrome(chromeBin, chromeArgs);
    const page = await connect(await connectFirstPage(chrome));
    const newTab = async () => {
      const target = await createPageTarget(chrome.debugPort);
      const cdp = new CdpClient(target.webSocketDebuggerUrl);
      await cdp.connect();
      return connect(cdp);
    };
    await page.open(url);
    await use({ ...page, newTab });
    assert.deepEqual(pageErrors, []);
  } finally {
    for (const cdp of clients) cdp.close();
    await stopChrome(chrome);
  }
}
