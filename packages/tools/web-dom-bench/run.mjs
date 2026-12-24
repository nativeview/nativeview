#!/usr/bin/env node
/**
 * Browser benchmark + edge-case check of the web backend's live DOM sync (`commit_live_dom`).
 *
 *   node packages/tools/web-dom-bench/run.mjs                 # edge cases + bench (1k, 10k rows)
 *   node packages/tools/web-dom-bench/run.mjs --check         # edge cases + 2 measured frames per scenario
 *   node packages/tools/web-dom-bench/run.mjs --sizes 1000 --frames 50 --out bench.json
 *
 * Builds `nativeview-web-dom-bench` for wasm32 (`--profile wasm-bench`, `dev` with --check),
 * runs wasm-bindgen, serves the output with the glue instrumented, and drives headless Chrome
 * over CDP. Per scenario it reports the median / p95 commit time, the commit + forced style and
 * layout time, and per-frame JS<->wasm crossings counted in the glue: `toJs` = strings decoded
 * from wasm memory (`getStringFromWasm0`), `toWasm` = strings encoded into wasm memory
 * (`passStringToWasm0`), `calls` = imported JS function calls. Counting runs in separate frames
 * from timing, so the timings carry no instrumentation overhead.
 */

import fs from "node:fs";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import {
  connectFirstPage,
  evalJs,
  findChromeBinary,
  launchHeadlessChrome,
  startStaticServer,
  stopChrome,
} from "../../../hosts/web-shell/e2e/cdp.mjs";

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
const CRATE = "nativeview-web-dom-bench";
const GLUE = "nativeview_web_dom_bench.js";

function parseArgs(argv) {
  const opts = { check: false, icons: false, styled: false, cpu: 1, sizes: [1000, 10000], frames: 30, out: "", build: true };
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--check") opts.check = true;
    else if (arg === "--icons") opts.icons = true;
    else if (arg === "--styled") opts.styled = true;
    else if (arg === "--cpu") opts.cpu = Number(argv[++i]);
    else if (arg === "--no-build") opts.build = false;
    else if (arg === "--sizes") opts.sizes = argv[++i].split(",").map(Number);
    else if (arg === "--frames") opts.frames = Number(argv[++i]);
    else if (arg === "--out") opts.out = argv[++i];
    else {
      console.log("Usage: run.mjs [--check] [--no-build] [--icons | --styled] [--cpu 20] [--sizes 1000,10000] [--frames 30] [--out <json>]");
      process.exit(arg === "-h" || arg === "--help" ? 0 : 2);
    }
  }
  if (opts.icons && opts.styled) throw new Error("Choose one mount scenario");
  if (opts.check) {
    opts.sizes = [64];
    opts.frames = 2;
  }
  return opts;
}

function run(cmd, args, env = {}) {
  const res = spawnSync(cmd, args, { cwd: REPO_ROOT, stdio: "inherit", env: { ...process.env, ...env } });
  if (res.status !== 0) throw new Error(`${cmd} ${args.join(" ")} failed (${res.status})`);
}

const TARGET_DIR = process.env.CARGO_TARGET_DIR
  ? path.resolve(REPO_ROOT, process.env.CARGO_TARGET_DIR)
  : path.join(REPO_ROOT, "target");

function build(profile) {
  const targetDir = TARGET_DIR;
  const outDir = path.join(targetDir, "web-dom-bench", profile);
  const wasm = path.join(targetDir, "wasm32-unknown-unknown", profile === "dev" ? "debug" : profile, "nativeview_web_dom_bench.wasm");
  run("cargo", ["rustc", "--locked", "-p", CRATE, "--lib", "--crate-type", "cdylib", "--target", "wasm32-unknown-unknown", "--profile", profile]);
  fs.rmSync(outDir, { recursive: true, force: true });
  // The generator every web build uses (`hosts/web-shell/build.sh`); no `wasm-bindgen` CLI is needed.
  run("cargo", ["run", "--locked", "-q", "-p", "nativeview-repo-tools", "--features", "web-pack", "--", "wasm", "bindgen", wasm, "--out-dir", outDir]);
  // Counting runs load an instrumented copy (`counted/`); timed runs load the untouched glue.
  const counted = path.join(outDir, "counted");
  for (const entry of fs.readdirSync(outDir)) {
    fs.cpSync(path.join(outDir, entry), path.join(counted, entry), { recursive: true });
  }
  const glue = path.join(counted, GLUE);
  fs.writeFileSync(glue, instrumentGlue(fs.readFileSync(glue, "utf8")));
  return outDir;
}

/** Counts string crossings and imported-function calls in the wasm-bindgen glue. */
function instrumentGlue(text) {
  const patches = [
    ["function getStringFromWasm0(ptr, len) {", "const x = globalThis.__nvXing; if (x) { x.toJs++; x.toJsBytes += len; }"],
    ["function passStringToWasm0(arg, malloc, realloc) {", "if (globalThis.__nvXing) globalThis.__nvXing.toWasm++;"],
    ["    return {\n        __proto__: null,\n", "globalThis.__nvWrapImports(import0);"],
  ];
  for (const [anchor, inject] of patches) {
    if (!text.includes(anchor)) throw new Error(`wasm-bindgen glue changed: anchor not found: ${anchor}`);
    text = anchor.startsWith("    return")
      ? text.replace(anchor, `    ${inject}\n${anchor}`)
      : text.replace(anchor, `${anchor} ${inject}`);
  }
  return text;
}

const PAGE = `<!doctype html><meta charset="utf-8"><body><script type="module">
for (const tag of ["x-observed", "x-observed-alt"]) {
  customElements.define(tag, class extends HTMLElement {
    static observedAttributes = ["tone"];
    toneChanges = 0;
    attributeChangedCallback() { this.toneChanges++; }
    connectedCallback() {
      if (tag === "x-observed-alt") this.classList.add("hydrated");
    }
  });
}
const counting = new URLSearchParams(location.search).has("count");
if (counting) {
  // Count both web-sys setters and innerHTML calls inside inline JS helpers.
  const descriptor = Object.getOwnPropertyDescriptor(Element.prototype, "innerHTML");
  Object.defineProperty(Element.prototype, "innerHTML", {
    ...descriptor,
    set(html) {
      if (globalThis.__nvXing) globalThis.__nvXing.parses++;
      descriptor.set.call(this, html);
    },
  });
}
globalThis.__nvWrapImports = (imports) => {
  for (const [name, fn] of Object.entries(imports)) {
    if (typeof fn !== "function") continue;
    const short = name.replace(/^__wbg_/, "").replace(/_[0-9a-f]{16}$/, "");
    imports[name] = function (...args) {
      const x = globalThis.__nvXing;
      if (x) { x.calls++; x.byImport[short] = (x.byImport[short] || 0) + 1; }
      return fn.apply(this, args);
    };
  }
};
const bench = await import(counting ? "./counted/${GLUE}" : "./${GLUE}");
await bench.default();
const reset = () => ({ toJs: 0, toJsBytes: 0, toWasm: 0, calls: 0, parses: 0, byImport: {} });
const quantile = (xs, q) => { const s = [...xs].sort((a, b) => a - b); return s[Math.min(s.length - 1, Math.floor(q * s.length))]; };
globalThis.__nvBench = {
  scenarios: bench.nv_dom_bench_scenarios().split(","),
  edgeCases: () => bench.nv_dom_sync_edge_cases(),
  // Mounts \`n\` rows \`samples\` times (the first \`warmup\` untimed) and keeps the last mount.
  mount(n, samples, warmup, icons, styled) {
    const times = [];
    let xing = null;
    for (let i = 0; i < samples; i++) {
      bench.nv_dom_bench_setup(n, icons, styled);
      xing = counting ? reset() : null;
      globalThis.__nvXing = xing;
      const t0 = performance.now();
      bench.nv_dom_bench_commit();
      const t1 = performance.now();
      globalThis.__nvXing = null;
      document.body.offsetHeight;
      if (i >= warmup) times.push([t1 - t0, performance.now() - t0]);
    }
    if (xing) xing.top = Object.entries(xing.byImport).sort((a, b) => b[1] - a[1]).slice(0, 8);
    return {
      ms: quantile(times.map((t) => t[0]), 0.5),
      p95Ms: quantile(times.map((t) => t[0]), 0.95),
      layoutMs: quantile(times.map((t) => t[1]), 0.5),
      xing,
      verify: bench.nv_dom_bench_verify(),
    };
  },
  run(scenario, frames, warmup) {
    const commit = [], withLayout = [];
    let frame = 0;
    for (let i = 0; i < warmup; i++) { bench.nv_dom_bench_prepare(scenario, frame++); bench.nv_dom_bench_commit(); }
    document.body.offsetHeight;
    const xing = counting ? reset() : null;
    for (let i = 0; i < frames; i++) {
      bench.nv_dom_bench_prepare(scenario, frame++);
      globalThis.__nvXing = xing;
      const t0 = performance.now();
      bench.nv_dom_bench_commit();
      const t1 = performance.now();
      globalThis.__nvXing = null;
      document.body.offsetHeight;
      const t2 = performance.now();
      commit.push(t1 - t0);
      withLayout.push(t2 - t0);
    }
    const per = (v) => v / frames;
    return {
      medianMs: quantile(commit, 0.5), p95Ms: quantile(commit, 0.95), layoutMedianMs: quantile(withLayout, 0.5),
      xing: xing && { toJs: per(xing.toJs), toJsBytes: per(xing.toJsBytes), toWasm: per(xing.toWasm), calls: per(xing.calls),
        top: Object.entries(xing.byImport).sort((a, b) => b[1] - a[1]).slice(0, 8).map(([k, v]) => [k, per(v)]) },
      verify: bench.nv_dom_bench_verify(),
    };
  },
};
globalThis.__nvBenchReady = true;
</script>`;

async function loadPage(cdp, base, counting) {
  await cdp.send("Page.navigate", { url: `${base}/index.html${counting ? "?count" : ""}` });
  const deadline = Date.now() + 30000;
  while (!(await evalJs(cdp, "Boolean(globalThis.__nvBenchReady)").catch(() => false))) {
    if (Date.now() > deadline) throw new Error("bench page did not load");
    await new Promise((r) => setTimeout(r, 50));
  }
}

const fmt = (v) => (v === undefined || v === null ? "-" : Number(v).toFixed(v >= 100 ? 0 : 2));

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  const profile = opts.check ? "dev" : "wasm-bench";
  const outDir = opts.build ? build(profile) : path.join(TARGET_DIR, "web-dom-bench", profile);
  fs.writeFileSync(path.join(outDir, "index.html"), PAGE);
  const { server, port } = await startStaticServer(outDir);
  const chrome = await launchHeadlessChrome(findChromeBinary());
  const errors = [];
  let cdp;
  try {
    cdp = await connectFirstPage(chrome);
    cdp.on("Runtime.exceptionThrown", (p) => errors.push(p.exceptionDetails?.exception?.description || p.exceptionDetails?.text));
    cdp.on("Runtime.consoleAPICalled", (p) => {
      if (p.type === "error") errors.push((p.args || []).map((a) => a.value ?? a.description).join(" "));
    });
    await cdp.send("Runtime.enable");
    const base = `http://127.0.0.1:${port}`;

    // Edge cases run at devicePixelRatio 2 (retina canvas backing stores); the bench at 1.
    await cdp.send("Emulation.setDeviceMetricsOverride", { width: 1280, height: 840, deviceScaleFactor: 2, mobile: false });
    await loadPage(cdp, base, false);
    const edge = await evalJs(cdp, "__nvBench.edgeCases()");
    console.log(`edge cases: ${edge}`);
    if (!edge.startsWith("OK")) throw new Error(edge);
    await cdp.send("Emulation.clearDeviceMetricsOverride");
    if (opts.check) {
      await loadPage(cdp, base, true);
      const styled = await evalJs(cdp, "__nvBench.mount(64, 1, 0, false, true)");
      if (styled.verify !== "OK") throw new Error(styled.verify);
      const icons = await evalJs(cdp, "__nvBench.mount(64, 1, 0, true)");
      if (icons.verify !== "OK" || icons.xing.parses !== 1) {
        throw new Error(`64 SVGs, expected one parse: ${JSON.stringify(icons)}`);
      }
    }

    await cdp.send("Emulation.setCPUThrottlingRate", { rate: opts.cpu });
    const mountsOnly = opts.icons || opts.styled;
    const results = { profile, icons: opts.icons, styled: opts.styled, cpu: opts.cpu, frames: opts.frames, sizes: {} };
    for (const n of opts.sizes) {
      const row = (results.sizes[n] = { mount: {}, scenarios: {} });
      for (const counting of [false, true]) {
        await loadPage(cdp, base, counting);
        const warmup = counting ? 0 : 2;
        const samples = counting ? 1 : (mountsOnly ? opts.frames : 5) + warmup;
        const mount = await evalJs(cdp, `__nvBench.mount(${n}, ${samples}, ${warmup}, ${opts.icons}, ${opts.styled})`);
        if (mount.verify !== "OK") throw new Error(`mount n=${n}: ${mount.verify}`);
        if (counting) row.mount.xing = mount.xing;
        else Object.assign(row.mount, { ms: mount.ms, p95Ms: mount.p95Ms, layoutMs: mount.layoutMs });
        if (mountsOnly) continue;
        const names = await evalJs(cdp, "__nvBench.scenarios");
        for (const [id, name] of names.entries()) {
          const frames = counting ? Math.min(opts.frames, 5) : opts.frames;
          const r = await evalJs(cdp, `__nvBench.run(${id}, ${frames}, ${counting ? 1 : 3})`);
          if (r.verify !== "OK") throw new Error(`${name} n=${n}: ${r.verify}`);
          const s = (row.scenarios[name] ??= {});
          if (counting) s.xing = r.xing;
          else Object.assign(s, { medianMs: r.medianMs, p95Ms: r.p95Ms, layoutMedianMs: r.layoutMedianMs });
        }
      }
      console.log(`\nn=${n} ${opts.icons ? "icons" : opts.styled ? "styled rows" : "rows"} (${profile}, ${opts.frames} frames) mount ${fmt(row.mount.ms)} ms (p95 ${fmt(row.mount.p95Ms)}, +layout ${fmt(row.mount.layoutMs)}), ${fmt(row.mount.xing.toJs)} toJs / ${fmt(row.mount.xing.toWasm)} toWasm`);
      if (opts.icons) {
        console.log(`  ${row.mount.xing.toJsBytes} bytes to JS, ${row.mount.xing.parses} innerHTML setters`);
        continue;
      }
      console.log(`  mount top calls: ${row.mount.xing.top.map(([k, v]) => `${k}=${v}`).join(" ")}`);
      if (opts.styled) continue;
      console.log("scenario            commit ms  p95 ms  +layout ms   toJs/frame  toWasm/frame  calls/frame");
      for (const [name, s] of Object.entries(row.scenarios)) {
        console.log(
          `${name.padEnd(19)} ${fmt(s.medianMs).padStart(9)} ${fmt(s.p95Ms).padStart(7)} ${fmt(s.layoutMedianMs).padStart(11)} ` +
            `${fmt(s.xing.toJs).padStart(12)} ${fmt(s.xing.toWasm).padStart(13)} ${fmt(s.xing.calls).padStart(12)}`,
        );
      }
      for (const [name, s] of Object.entries(row.scenarios)) {
        console.log(`  ${name} top calls/frame: ${s.xing.top.map(([k, v]) => `${k}=${fmt(v)}`).join(" ")}`);
      }
    }
    if (errors.length) throw new Error(`page errors:\n${errors.join("\n")}`);
    if (opts.out) fs.writeFileSync(opts.out, `${JSON.stringify(results, null, 2)}\n`);
  } finally {
    try {
      cdp?.close();
    } catch {}
    await stopChrome(chrome);
    server.close();
  }
}

main().catch((err) => {
  console.error(err.stack || String(err));
  process.exit(1);
});
