#!/usr/bin/env node
// Headless-Chrome check of a measure.sh output dir (fine-grained counter + nve_dom.js): real CDP
// mouse clicks on Increment / Reset, the visible count must follow, no page errors.
// Usage: node browser-check.mjs <out_dir>
import http from "node:http";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawn } from "node:child_process";

const DIR = path.resolve(process.argv[2]);
const CHROME = process.env.NVE_CHROME_BIN || "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const MIME = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm" };
const server = http.createServer((req, res) => {
  const file = path.join(DIR, decodeURIComponent(new URL(req.url, "http://x").pathname));
  if (!file.startsWith(DIR) || !fs.existsSync(file)) return res.writeHead(404).end();
  res.writeHead(200, { "content-type": MIME[path.extname(file)] || "application/octet-stream" });
  fs.createReadStream(file).pipe(res);
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const profile = fs.mkdtempSync(path.join(os.tmpdir(), "nve-fg-check-"));
const chrome = spawn(CHROME, ["--headless=new", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--window-size=800,600", "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
const done = (code) => { chrome.kill(); server.close(); try { fs.rmSync(profile, { recursive: true, force: true }); } catch {} process.exit(code); };
const wsUrl = await new Promise((resolve, reject) => {
  let buf = "";
  chrome.stderr.on("data", (d) => { buf += d; const m = buf.match(/DevTools listening on (ws:\S+)/); if (m) resolve(m[1]); });
  chrome.on("exit", () => reject(new Error("chrome exited:\n" + buf)));
});
const [target] = (await (await fetch(`http://127.0.0.1:${new URL(wsUrl).port}/json/list`)).json()).filter((t) => t.type === "page");
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((r) => (ws.onopen = r));
let seq = 0;
const pending = new Map(), errors = [];
ws.onmessage = (m) => {
  const msg = JSON.parse(m.data);
  if (msg.method === "Runtime.exceptionThrown") errors.push(msg.params.exceptionDetails.exception?.description || msg.params.exceptionDetails.text);
  pending.get(msg.id)?.(msg);
  pending.delete(msg.id);
};
const cdp = (method, params = {}) => new Promise((r) => { const id = ++seq; pending.set(id, r); ws.send(JSON.stringify({ id, method, params })); });
const evaluate = async (expression) => (await cdp("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true })).result.result.value;
const until = async (expr) => { for (let i = 0; i < 200; i++) { if (await evaluate(expr)) return true; await new Promise((r) => setTimeout(r, 20)); } return false; };
await cdp("Runtime.enable");
await cdp("Page.navigate", { url: `http://127.0.0.1:${server.address().port}/index.html` });
if (!(await until("window.nveReady === true"))) { console.error("not ready", errors); done(1); }

const countText = () => evaluate(`[...document.querySelectorAll('#app *')].map(e => e.childNodes.length === 1 && e.firstChild.nodeType === 3 ? e.textContent : '').find(t => t.startsWith('Count:'))`);
const click = async (label) => {
  const r = await evaluate(`(() => { const t = [...document.querySelectorAll('#app *')].find(e => e.textContent === ${JSON.stringify(label)} && e.children.length === 0); const b = t.getBoundingClientRect(); return [b.x + b.width / 2, b.y + b.height / 2]; })()`);
  for (const type of ["mousePressed", "mouseReleased"]) await cdp("Input.dispatchMouseEvent", { type, x: r[0], y: r[1], button: "left", clickCount: 1 });
};
const seen = [await countText()];
for (const label of ["Increment +", "Increment +", "Increment +", "Reset", "Increment +"]) {
  const before = await countText();
  await click(label);
  let now = before;
  for (let i = 0; i < 50 && now === before; i++) { await new Promise((r) => setTimeout(r, 20)); now = await countText(); }
  seen.push(now);
}
const want = ["Count: 0", "Count: 1", "Count: 2", "Count: 3", "Count: 0", "Count: 1"];
const ok = JSON.stringify(seen) === JSON.stringify(want) && errors.length === 0;
console.log(ok ? "PASS" : "FAIL", JSON.stringify(seen), errors.length ? errors : "");
done(ok ? 0 : 1);
