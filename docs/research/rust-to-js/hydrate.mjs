// Loads a live docs page in Chrome and reports hydration + client-navigation timing under:
//   native        stock Chrome, real WebAssembly
//   poly          polywasm installed as globalThis.WebAssembly (JIT on)
//   w2js          wasm2js build from ./wasm2js.sh served in place of the site's glue (JIT on)
//   jitless-*     same, with --js-flags=--jitless (V8 then has no WebAssembly: closest to Lockdown Mode)
//   jitless       no fallback at all (expect "WebAssembly is not defined")
// usage: npm i playwright-core polywasm && node hydrate.mjs <mode> [path] [W2JS_DIR=<wasm2js.sh out>]
// w2js swaps only the glue + wasm, so the page HTML must come from the same commit (else mismatches).
import { chromium } from "playwright-core";
import fs from "node:fs";
import { createRequire } from "node:module";

const [mode, path = "/docs/"] = process.argv.slice(2);
const ORIGIN = process.env.ORIGIN ?? "https://nativeview.org";
const CHROME = process.env.CHROME ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const W2JS = process.env.W2JS_DIR;
const NAV = process.env.NONAV ? [] : ["/docs/getting-started/quickstart", "/docs/reference/cli", "/docs/getting-started/quickstart", "/docs/reference/cli"];
const fallback = mode.replace(/^jitless-?/, "");
const polywasm = fs.readFileSync(createRequire(import.meta.url).resolve("polywasm/index.min.js"), "utf8");
const js = (body) => ({ body, contentType: "text/javascript" });

const browser = await chromium.launch({ executablePath: CHROME, headless: true, args: mode.startsWith("jitless") ? ["--js-flags=--jitless"] : [] });
const page = await browser.newPage();
const errors = [];
page.on("pageerror", (e) => errors.push(e.message.slice(0, 200)));
page.on("console", (m) => m.type() === "error" && errors.push(m.text().slice(0, 200)));

const inject = { poly: '<script type="module">import{WebAssembly as W}from"/__polywasm.js";globalThis.WebAssembly=W;</script>', w2js: '<script type="module">import "/__shim.js";</script>' }[fallback];
if (inject) {
  await page.route("**/__polywasm.js", (r) => r.fulfill(js(polywasm)));
  if (fallback === "w2js") {
    await page.route("**/__shim.js", (r) => r.fulfill(js(fs.readFileSync(`${W2JS}/shim.js`))));
    await page.route("**/factory.min.js", (r) => r.fulfill(js(fs.readFileSync(`${W2JS}/factory.min.js`))));
    await page.route(/\/assets\/nativeview_docs_site\.[0-9a-f]+\.js$/, (r) => r.fulfill(js(fs.readFileSync(`${W2JS}/nativeview_docs_site.js`))));
    await page.route("**/assets/snippets/**", (r) => r.fulfill(js(fs.readFileSync(`${W2JS}/${new URL(r.request().url()).pathname.slice(8)}`))));
    await page.route("**/assets/nativeview_docs_site_bg.wasm", (r) => r.fulfill({ body: "" }));
  }
  await page.route((u) => u.pathname === path, async (r) => {
    const res = await r.fetch();
    const html = (await res.text()).replace(/ integrity="[^"]*"/g, "").replace('<script type="module">', inject + '<script type="module">');
    await r.fulfill({ response: res, body: html });
  });
}
await page.addInitScript(() => addEventListener("nv:docs-hydrated", (e) => (window.__hyd = { t: performance.now(), d: e.detail })));
await page.goto(ORIGIN + path, { waitUntil: "load" });
await page.waitForFunction(() => window.__hyd, null, { timeout: 120000 }).catch(() => {});
const hydration = await page.evaluate(() => window.__hyd && { ms: Math.round(window.__hyd.t), adopted: window.__hyd.d?.adopted, mismatches: window.__hyd.d?.mismatches });
const navigation = [];
for (const href of hydration ? NAV : []) {
  navigation.push(await page.evaluate(async (href) => {
    const a = [...document.querySelectorAll("a[href]")].find((x) => x.getAttribute("href") === href);
    if (!a) return { href, ms: null };
    const h1 = document.querySelector("h1")?.textContent, t0 = performance.now();
    a.click();
    while (performance.now() - t0 < 60000) {
      await new Promise((r) => requestAnimationFrame(r));
      if (location.pathname.startsWith(href) && document.querySelector("h1")?.textContent !== h1) break;
    }
    return { href, ms: Math.round(performance.now() - t0) };
  }, href));
}
console.log(JSON.stringify({ mode, path, hydration, navigation, errors: errors.slice(0, 3) }));
await browser.close();
