#!/usr/bin/env node
/**
 * Live Chrome check of the `module-camera` stage on `/docs/modules/camera`: demo viewfinder,
 * real `getUserMedia` stream (Chrome's fake camera), a captured photo with its real size, Stop,
 * release on SPA navigation, and the denied state — light and dark, desktop and 390 px mobile.
 * Screenshots of the stage land in `--shots-dir`.
 *
 *   node examples/nativeview-docs-site/e2e/camera_stage.mjs <distDir> [--shots-dir DIR]
 */

import fs from "node:fs";
import path from "node:path";
import { realClick } from "./pass2.mjs";
import {
  assert,
  createPageCdp,
  findChromeBinary,
  launchHeadlessChrome,
  parseArgs,
  startStaticServer,
} from "./suites/harness.mjs";

const ROUTE = "/docs/modules/camera";
const sel = (id) => `[data-testid="${id}"]`;
const text = (id) => `(document.querySelector('${sel(id)}')?.textContent ?? "")`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** Records every stream the page opens so the check can see whether it was released. */
const TRACK_STREAMS = `(() => {
  if (window.__nvStreams) return;
  window.__nvStreams = [];
  const md = navigator.mediaDevices;
  const gum = md.getUserMedia.bind(md);
  md.getUserMedia = async (c) => { const s = await gum(c); window.__nvStreams.push(s); return s; };
})()`;
const LIVE_TRACKS = `(window.__nvStreams || []).flatMap((s) => s.getTracks()).filter((t) => t.readyState === "live").length`;

async function openStage(cdp, origin, theme, viewport) {
  // Installed before any page script, so a stream opened during hydration is counted too.
  if (!cdp.tracksStreams) {
    await cdp.send("Page.addScriptToEvaluateOnNewDocument", { source: TRACK_STREAMS });
    cdp.tracksStreams = true;
  }
  await cdp.setViewport(viewport.w, viewport.h, viewport.mobile, 2);
  await cdp.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: theme }] });
  await cdp.navigate(`${origin}/`);
  await cdp.eval(`localStorage.setItem("nv-docs-theme-mode", ${JSON.stringify(theme)})`);
  await cdp.navigate(`${origin}${ROUTE}`);
  await cdp.waitFor(`!!window.__NV_DOCS__ || !!window.__NV_DOCS_ERROR__`, 15000, "docs hydration");
  assert(!(await cdp.eval(`!!window.__NV_DOCS_ERROR__`)), "docs hydrated without error");
  await cdp.waitFor(`!!document.querySelector('${sel("camera-stage-enable")}')`, 10000, "stage in demo mode");
  assert(await cdp.eval(`Array.isArray(window.__nvStreams)`), "stream tracker installed before hydration");
}

async function shoot(cdp, shotsDir, name) {
  const rect = await cdp.eval(`(() => {
    const el = document.querySelector('${sel("camera-stage-root")}');
    el.scrollIntoView({ block: "center" });
    const r = el.getBoundingClientRect();
    return { x: r.left, y: r.top, w: r.width, h: r.height };
  })()`);
  await sleep(250);
  const pad = 16;
  const clip = { x: Math.max(0, rect.x - pad), y: Math.max(0, rect.y - pad), width: rect.w + pad * 2, height: rect.h + pad * 2, scale: 1 };
  const { data } = await cdp.send("Page.captureScreenshot", { format: "png", clip, captureBeyondViewport: true });
  const out = path.join(shotsDir, `${name}.png`);
  fs.writeFileSync(out, Buffer.from(data, "base64"));
  console.log(`  shot ${out} (${Math.round(rect.w)}×${Math.round(rect.h)})`);
  return rect;
}

async function scenario(debugPort, origin, shotsDir, theme, viewport) {
  const tag = `${viewport.name}-${theme}`;
  const { cdp } = await createPageCdp(debugPort);
  try {
    await openStage(cdp, origin, theme, viewport);
    assert((await cdp.eval(text("camera-stage-status"))) === "Demo preview", `${tag}: demo status`);
    assert((await cdp.eval(LIVE_TRACKS)) === 0, `${tag}: no camera before the reader asks`);
    const fallback = await shoot(cdp, shotsDir, `camera-${tag}-fallback`);
    assert(Math.abs(fallback.w - (await cdp.eval(`document.querySelector('${sel("camera-stage-root")}').parentElement.getBoundingClientRect().width`))) < 1,
      `${tag}: stage fills its container`);

    await realClick(cdp, sel("camera-stage-enable"));
    await cdp.waitFor(`${text("camera-stage-status")}.startsWith("Live")`, 15000, `${tag}: live`);
    await cdp.waitFor(`(() => { const v = document.querySelector('${sel("camera-stage-preview")}'); return v && v.readyState >= 2 && v.videoWidth > 0; })()`, 10000, `${tag}: video frames`);
    await realClick(cdp, sel("camera-stage-shutter"));
    await cdp.waitFor(`/^\\d+ × \\d+$/.test(${text("camera-stage-photo-meta")}) && ${text("camera-stage-note")} === "JPEG"`, 10000, `${tag}: photo`);
    await cdp.waitFor(`(() => { const i = document.querySelector('${sel("camera-stage-photo")}'); const img = i?.tagName === "IMG" ? i : i?.querySelector("img"); return !!img && img.complete && img.naturalWidth > 0; })()`, 10000, `${tag}: thumbnail decoded`);
    console.log(`  ${tag}: ${await cdp.eval(text("camera-stage-status"))} · ${await cdp.eval(text("camera-stage-photo-meta"))}`);
    await shoot(cdp, shotsDir, `camera-${tag}-live`);

    await realClick(cdp, sel("camera-stage-stop"));
    await cdp.waitFor(`${text("camera-stage-status")} === "Stopped"`, 5000, `${tag}: stopped`);
    await cdp.waitFor(`${LIVE_TRACKS} === 0`, 5000, `${tag}: Stop releases the camera`);

    // Live again, then leave the page through an in-app link: unmount releases the camera.
    await realClick(cdp, sel("camera-stage-enable"));
    await cdp.waitFor(`${text("camera-stage-status")}.startsWith("Live")`, 15000, `${tag}: live again`);
    await cdp.eval(`(document.querySelector('a[href$="/docs/modules/motion"]') ?? [...document.querySelectorAll('a[href*="/docs/"]')].find((a) => !a.href.includes("camera"))).click()`);
    await cdp.waitFor(`!document.querySelector('${sel("camera-stage-root")}')`, 10000, `${tag}: navigated away`);
    await cdp.waitFor(`${LIVE_TRACKS} === 0`, 5000, `${tag}: navigation releases the camera`);
    assertClean(cdp, tag);
  } finally {
    cdp.close();
  }
}

function assertClean(cdp, tag) {
  assert(cdp.pageErrors.length === 0, `${tag}: page errors ${cdp.pageErrors.join(" | ")}`);
  const errors = cdp.consoleErrors.filter((e) => !/Permission denied|NotAllowedError/i.test(e));
  assert(errors.length === 0, `${tag}: console errors ${errors.join(" | ")}`);
}

/** In a browser that refuses the permission prompt: explanation + Retry, demo viewfinder kept. */
async function deniedScenario(debugPort, origin, shotsDir, theme, viewport) {
  const tag = `${viewport.name}-${theme}`;
  const { cdp } = await createPageCdp(debugPort);
  try {
    await openStage(cdp, origin, theme, viewport);
    await realClick(cdp, sel("camera-stage-enable"));
    await cdp.waitFor(`!!document.querySelector('${sel("camera-stage-blocked")}')`, 10000, `${tag}: denied`);
    console.log(`  ${tag}: ${await cdp.eval(text("camera-stage-blocked-title"))} — ${await cdp.eval(text("camera-stage-blocked-body"))}`);
    assert((await cdp.eval(LIVE_TRACKS)) === 0, `${tag}: no stream after a refusal`);
    assert(await cdp.eval(`!!document.querySelector('${sel("camera-stage-retry")}')`), `${tag}: Retry offered`);
    await shoot(cdp, shotsDir, `camera-${tag}-denied`);
    assertClean(cdp, tag);
  } finally {
    cdp.close();
  }
}

const VIEWPORTS = [
  { name: "desktop", w: 1440, h: 900, mobile: false },
  { name: "mobile", w: 390, h: 844, mobile: true },
];

async function eachCase(chromeArgs, fn) {
  const chrome = await launchHeadlessChrome(findChromeBinary(), chromeArgs);
  try {
    for (const viewport of VIEWPORTS) {
      for (const theme of ["light", "dark"]) await fn(chrome.debugPort, theme, viewport);
    }
  } finally {
    try { chrome.proc.kill("SIGKILL"); } catch {}
  }
}

async function run() {
  const { distDir, shotsDir, basePath } = parseArgs(process.argv.slice(2));
  fs.mkdirSync(shotsDir, { recursive: true });
  const { server, port } = await startStaticServer(distDir, basePath);
  const origin = `http://127.0.0.1:${port}${basePath}`;
  try {
    await eachCase(["--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream"],
      (port_, theme, viewport) => scenario(port_, origin, shotsDir, theme, viewport));
    await eachCase(["--use-fake-device-for-media-stream", "--deny-permission-prompts"],
      (port_, theme, viewport) => deniedScenario(port_, origin, shotsDir, theme, viewport));
    console.log("camera stage: all scenarios passed");
  } finally {
    server.close();
  }
}

run().catch((err) => {
  console.error(err);
  process.exit(1);
});
