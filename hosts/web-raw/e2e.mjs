#!/usr/bin/env node
// Headless-Chrome check of the wasm-bindgen-free host (pkg/<app>-raw, nve_dom.js) against the
// wasm-bindgen + nve-backend-web baseline (pkg/<app>-wb): the same scenario runs on both with real
// CDP input, every step must produce byte-identical DOM, and per-press round-trip time is reported.
// Usage: ./build.sh && node e2e.mjs [counter] [studio]
import http from "node:http";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawn } from "node:child_process";
import { fileURLToPath } from "node:url";

const PKG = path.join(path.dirname(fileURLToPath(import.meta.url)), "pkg");
const CHROME = process.env.NVE_CHROME_BIN || "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const MIME = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm" };
const apps = process.argv.slice(2).length ? process.argv.slice(2) : ["counter", "studio"];
// HYBRID=1: compare pkg/<app>-hybrid instead of pkg/<app>-raw against the wb baseline.
const RAW = process.env.HYBRID === "1" ? "hybrid" : "raw";

const server = http.createServer((req, res) => {
  const file = path.join(PKG, decodeURIComponent(new URL(req.url, "http://x").pathname));
  if (!file.startsWith(PKG) || !fs.existsSync(file)) return res.writeHead(404).end();
  res.writeHead(200, { "content-type": MIME[path.extname(file)] || "application/octet-stream" });
  fs.createReadStream(file).pipe(res);
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const base = `http://127.0.0.1:${server.address().port}`;

const profile = fs.mkdtempSync(path.join(os.tmpdir(), "nve-web-raw-e2e-"));
const chrome = spawn(CHROME, ["--headless=new", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--window-size=1280,800", "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
process.on("exit", () => { chrome.kill(); try { fs.rmSync(profile, { recursive: true, force: true, maxRetries: 5 }); } catch {} });
const wsUrl = await new Promise((resolve, reject) => {
  let buf = "";
  chrome.stderr.on("data", (d) => { buf += d; const m = buf.match(/DevTools listening on (ws:\S+)/); if (m) resolve(m[1]); });
  chrome.on("exit", () => reject(new Error("chrome exited:\n" + buf)));
});
const [target] = (await (await fetch(`http://127.0.0.1:${new URL(wsUrl).port}/json/list`)).json()).filter((t) => t.type === "page");
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((r) => (ws.onopen = r));
let seq = 0;
const pending = new Map();
const pageErrors = [];
ws.onmessage = (m) => {
  const msg = JSON.parse(m.data);
  if (msg.method === "Runtime.exceptionThrown") pageErrors.push(msg.params.exceptionDetails.exception?.description || msg.params.exceptionDetails.text);
  if (msg.method === "Runtime.consoleAPICalled" && msg.params.type === "error") pageErrors.push(msg.params.args.map((a) => a.value ?? a.description).join(" "));
  pending.get(msg.id)?.(msg);
  pending.delete(msg.id);
};
const cdp = (method, params = {}) => new Promise((r) => { const id = ++seq; pending.set(id, r); ws.send(JSON.stringify({ id, method, params })); });
await cdp("Runtime.enable");
await cdp("Emulation.setDeviceMetricsOverride", { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false });

const evaluate = async (expression) => {
  const { result } = await cdp("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
  if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description || JSON.stringify(result.exceptionDetails));
  return result.result.value;
};
const waitFor = async (expr, what) => {
  for (let i = 0; i < 200; i++) { if (await evaluate(expr)) return; await new Promise((r) => setTimeout(r, 25)); }
  throw new Error(`timeout: ${what}\npage errors:\n${pageErrors.join("\n")}`);
};
const q = (sel) => `document.querySelector(${JSON.stringify(sel)})`;
const click = async (sel) => {
  const box = await evaluate(`(() => { const e = ${sel}; e.scrollIntoView({ block: "center" }); const r = e.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
  for (const type of ["mousePressed", "mouseReleased"]) await cdp("Input.dispatchMouseEvent", { type, x: box[0], y: box[1], button: "left", clickCount: 1 });
};
const type = async (sel, text) => { await click(sel); await evaluate(`(${sel}).select?.()`); await cdp("Input.insertText", { text }); };
const key = async (k, code, vk, modifiers = 0) => { for (const t of ["keyDown", "keyUp"]) await cdp("Input.dispatchKeyEvent", { type: t, key: k, code, windowsVirtualKeyCode: vk, modifiers }); };
const appText = `document.getElementById("app").innerText`;
const has = (s) => `${appText}.includes(${JSON.stringify(s)})`;

const failures = [];
const check = (ok, msg) => { if (!ok) failures.push(msg); console.log(`${ok ? "ok  " : "FAIL"} ${msg}`); };

const scenarios = {
  counter: [
    ["mount", has("Count: 0")],
    ["press Increment twice", async () => { await click(`[...document.querySelectorAll("button")].find(b => b.innerText.includes("Increment"))`); await click(`[...document.querySelectorAll("button")].find(b => b.innerText.includes("Increment"))`); }, has("Count: 2")],
    ["press Reset", () => click(`[...document.querySelectorAll("button")].find(b => b.innerText.includes("Reset"))`), has("Count: 0")],
    ["press on nested text bubbles to pressable", () => evaluate(`[...document.querySelectorAll("button span")].find(s => s.innerText.includes("Increment")).click()`), has("Count: 1")],
  ],
  studio: [
    ["mount", has("AET-101")],
    ["type into board search", () => type(q('[testid="board-search-input"]'), "AppKit"), `${has("AET-102")} && !${has("AET-101")}`],
    ["clear board search", () => click(q('[testid="board-search-clear"]')), has("AET-101")],
    ["composer Enter submit", async () => { await type(q('[testid="board-new-task-input"]'), "Ship Web Canvas E2E"); await key("Enter", "Enter", 13); }, `${has("AET-105")} && ${has("Ship Web Canvas E2E")}`],
    ["advance task status", () => click(q('[testid="task-status-1"]')), has("Done (2)")],
    ["Cmd+K opens palette", () => key("k", "KeyK", 75, 4), `!!${q('[testid="command-palette"]')}`],
    ["palette filter + ArrowDown + Enter", async () => { await type(q('[testid="palette-input"]'), "Accent:"); await key("ArrowDown", "ArrowDown", 40); await key("Enter", "Enter", 13); }, `!${q('[testid="command-palette"]')}`],
    ["nav metrics (canvas sparkline)", () => click(q('[testid="nav-metrics"]')), `+(${q('[testid="metrics-sparkline-canvas"]')}?.getAttribute("data-nve-draw-ops")) > 0`],
    ["nav stream + scroll", async () => { await click(q('[testid="nav-stream"]')); await evaluate(`(() => { const v = ${q('[testid="stream-viewport"]')}; v.scrollTop = 4000; v.dispatchEvent(new Event("scroll")); })()`); }, `!!${q('[testid="stream-viewport"]')}`],
    ["nav docs", () => click(q('[testid="nav-docs"]')), `!!${q('[testid="docs-header"]')}`],
  ],
};

for (const app of apps) {
  const snaps = {};
  for (const variant of [RAW, "wb"]) {
    await cdp("Page.navigate", { url: `${base}/${app}-${variant}/index.html` });
    await waitFor("window.nveReady === true", `${app}-${variant} mount`);
    snaps[variant] = [];
    for (const [name, act, cond] of scenarios[app]) {
      if (typeof act === "function") await act();
      await waitFor(cond ?? act, `${app}-${variant}: ${name}`).then(() => check(true, `${app}-${variant}: ${name}`), (e) => check(false, e.message));
      snaps[variant].push(await evaluate(`document.getElementById("app").outerHTML`));
    }
  }
  for (let i = 0; i < snaps[RAW].length; i++) {
    const same = snaps[RAW][i] === snaps.wb[i];
    check(same, `${app}: DOM parity ${RAW} == wb after "${scenarios[app][i][0]}" (${snaps[RAW][i].length} chars)`);
    if (!same) {
      const a = snaps[RAW][i], b = snaps.wb[i];
      let k = 0;
      while (k < a.length && a[k] === b[k]) k++;
      console.log(`  first diff at ${k}:\n  raw: …${a.slice(Math.max(0, k - 160), k + 160)}\n  wb:  …${b.slice(Math.max(0, k - 160), k + 160)}`);
    }
  }
}

// Per-press round trip on a fresh page (DOM event -> dispatch -> render -> DOM apply), then (studio)
// the metrics sparkline canvas must have ink in both variants.
const pressTarget = { counter: `[...document.querySelectorAll("button")].find(b => b.innerText.includes("Increment"))`, studio: q('[testid="task-status-1"]') };
for (const app of apps) {
  for (const variant of [RAW, "wb"]) {
    await cdp("Page.navigate", { url: `${base}/${app}-${variant}/index.html` });
    await waitFor("window.nveReady === true", `${app}-${variant} mount`);
    const n = app === "counter" ? 2000 : 300;
    const us = await evaluate(`(() => { const b = ${pressTarget[app]}; const t = performance.now(); for (let i = 0; i < ${n}; i++) b.click(); return (performance.now() - t) / ${n} * 1000; })()`);
    console.log(`     ${app}-${variant}: ${us.toFixed(1)} us per press over ${n} presses`);
    if (app !== "studio") continue;
    await click(q('[testid="nav-metrics"]'));
    await waitFor(`!!${q('[testid="metrics-sparkline-canvas"]')}`, "sparkline");
    const ink = await evaluate(`(() => { const c = ${q('[testid="metrics-sparkline-canvas"]')}; const d = c.getContext("2d").getImageData(0, 0, c.width, c.height).data; let n = 0; for (let i = 3; i < d.length; i += 4) n += d[i] > 0; return n; })()`);
    check(ink > 100, `studio-${variant}: sparkline canvas painted (${ink} inked px)`);
  }
}

check(pageErrors.length === 0, `no page errors ${pageErrors.join("; ")}`);
ws.close();
server.close();
process.exit(failures.length ? 1 : 0);
