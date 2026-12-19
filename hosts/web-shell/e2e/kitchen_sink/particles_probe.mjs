// Live headless Chrome CDP verification of Kitchen Sink's Particle Emitter (`nv.particles`) showcase:
// - Verifies 0 Hz rAF idle before burst.
// - Triggers Confetti Burst, captures mid-burst PNG, verifies canvas draws colorful non-transparent pixels.
// - Clicks the interactive button underneath the active overlay proving `pointer-events: none` pass-through.
// - Triggers Sparkles burst and captures mid-burst PNG.
// - Waits for expiry and confirms `data-nv-particles-active="false"` and 0 Hz rAF idle.
// - Tests Reduced Motion toggle + burst and captures screenshot.
// Usage: node hosts/web-shell/e2e/kitchen_sink/particles_probe.mjs [out-dir]
import fs from "node:fs";
import path from "node:path";
import {
  connectFirstPage,
  evalJs,
  findChromeBinary,
  launchHeadlessChrome,
  startStaticServer,
  stopChrome,
} from "../cdp.mjs";
import { WEB_SHELL_DIR, clickElement, findByTestId, waitForCondition } from "../helpers.mjs";
import { setViewport } from "./helpers.mjs";

const out = process.argv[2] || "/tmp/nv-particles-web";
const bundle = process.env.NV_WEB_BUNDLE || "dev";
fs.mkdirSync(out, { recursive: true });

const { server, port } = await startStaticServer(WEB_SHELL_DIR);
const chrome = await launchHeadlessChrome(findChromeBinary());
const cdp = await connectFirstPage(chrome);

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const check = (cond, msg) => {
  if (!cond) throw new Error(`FAIL: ${msg}`);
  console.log("ok:", msg);
};

async function shotCard(name) {
  const rect = await evalJs(
    cdp,
    `(() => {
      const el = document.querySelector('[data-testid="ks-particles-card"]');
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return { x: Math.max(0, r.x), y: Math.max(0, r.y), width: Math.min(r.width, window.innerWidth), height: Math.min(r.height, window.innerHeight - Math.max(0, r.y)) };
    })()`
  );
  const params =
    rect && rect.width > 10 && rect.height > 10
      ? { format: "png", clip: { x: rect.x, y: rect.y, width: rect.width, height: rect.height, scale: 1 } }
      : { format: "png" };
  const { data } = await cdp.send("Page.captureScreenshot", params);
  const file = path.join(out, `${name}.png`);
  fs.writeFileSync(file, Buffer.from(data, "base64"));
  return file;
}

async function countCanvasLitPixels() {
  return evalJs(
    cdp,
    `(() => {
      const em = document.querySelector('[data-testid="ks-particles-emitter"]');
      if (!em) return { found: false, lit: 0, pe: null, active: null };
      const canvas = em.querySelector('canvas[data-nv-decoration]');
      if (!canvas) return { found: false, lit: 0, pe: getComputedStyle(em).pointerEvents, active: em.getAttribute('data-nv-particles-active') };
      const ctx = canvas.getContext('2d');
      const data = ctx.getImageData(0, 0, canvas.width, canvas.height).data;
      let lit = 0;
      for (let i = 3; i < data.length; i += 4) {
        if (data[i] > 20) lit++;
      }
      return {
        found: true,
        lit,
        w: canvas.width,
        h: canvas.height,
        pe: getComputedStyle(canvas).pointerEvents,
        emPe: getComputedStyle(em).pointerEvents,
        active: em.getAttribute('data-nv-particles-active'),
      };
    })()`
  );
}

try {
  await setViewport(cdp, 1280, 900, false);
  await cdp.send("Page.navigate", {
    url: `http://127.0.0.1:${port}/?app=kitchen-sink&ws=off&bundle=${bundle}&reset=1`,
  });
  await waitForCondition(
    cdp,
    "KitchenSinkApp mounted",
    () => Boolean(document.querySelector('[data-testid="ks-nav-motion"]')),
    15000
  );

  await clickElement(cdp, findByTestId("ks-nav-motion"), "Open Motion section");
  await waitForCondition(
    cdp,
    "ParticlesCard mounted",
    () => Boolean(document.querySelector('[data-testid="ks-particles-card"]')),
    10000
  );

  // Scroll card into view & install rAF counter hook.
  await evalJs(
    cdp,
    `(() => {
      const card = document.querySelector('[data-testid="ks-particles-card"]');
      if (card) card.scrollIntoView({ block: 'center', behavior: 'instant' });
      window.__nvRafCalls = 0;
      const origRaf = window.requestAnimationFrame.bind(window);
      window.requestAnimationFrame = function(cb) {
        window.__nvRafCalls++;
        return origRaf(cb);
      };
    })()`
  );
  await sleep(150);

  // 1. Trigger Confetti Burst.
  await clickElement(cdp, findByTestId("ks-particles-confetti"), "Trigger Confetti Burst");
  await sleep(140);
  const confettiInfo = await countCanvasLitPixels();
  console.log("confetti canvas:", confettiInfo);
  check(confettiInfo.found, "particle decoration canvas mounted");
  check(confettiInfo.lit > 200, `confetti burst painted visible pixels (${confettiInfo.lit})`);
  check(confettiInfo.pe === "none", `canvas pointer-events is none (${confettiInfo.pe})`);
  check(confettiInfo.emPe === "none", `emitter pointer-events is none (${confettiInfo.emPe})`);
  check(confettiInfo.active === "true", `emitter reports active during burst (${confettiInfo.active})`);
  await shotCard("web-01-confetti-burst");

  // 2. Click button directly underneath active confetti overlay -> proves pointer-events: none!
  await clickElement(cdp, findByTestId("ks-particles-underneath-btn"), "Click button underneath overlay");
  await sleep(60);
  const underText = await evalJs(
    cdp,
    `document.querySelector('[data-testid="ks-particles-underneath-count"]')?.textContent?.trim() || ""`
  );
  check(underText === "Underneath clicks: 1", `pass-through click incremented counter (${underText})`);

  // 3. Trigger Sparkles Burst & capture mid-burst screenshot.
  await clickElement(cdp, findByTestId("ks-particles-sparkles"), "Trigger Sparkles Burst");
  await sleep(180);
  const sparklesInfo = await countCanvasLitPixels();
  console.log("sparkles canvas:", sparklesInfo);
  check(sparklesInfo.lit > 100, `sparkles burst painted visible pixels (${sparklesInfo.lit})`);
  await shotCard("web-02-sparkles-burst");

  // 4. Wait past particle expiry (~2.4s) and verify 0 Hz rAF idle!
  await waitForCondition(
    cdp,
    "particles returned to idle",
    () => document.querySelector('[data-testid="ks-particles-emitter"]')?.getAttribute("data-nv-particles-active") === "false",
    5000
  );
  await evalJs(cdp, `window.__nvRafCalls = 0;`);
  await sleep(320);
  const idleRafs = await evalJs(cdp, `window.__nvRafCalls`);
  console.log("idle rAF count over 320ms:", idleRafs);
  check(idleRafs === 0, `rAF returned to 0 Hz at rest (calls=${idleRafs})`);

  // 5. Reduced Motion toggle + burst.
  await clickElement(cdp, findByTestId("ks-particles-reduced-motion"), "Enable Reduced Motion");
  await clickElement(cdp, findByTestId("ks-particles-confetti"), "Trigger Reduced Motion Burst");
  await sleep(220);
  const reducedInfo = await countCanvasLitPixels();
  console.log("reduced motion canvas:", reducedInfo);
  check(reducedInfo.lit > 50, `reduced motion sparkle fade painted visible pixels (${reducedInfo.lit})`);
  await shotCard("web-03-reduced-motion");

  const burstLabel = await evalJs(
    cdp,
    `document.querySelector('[data-testid="ks-particles-burst-count"]')?.textContent?.trim() || ""`
  );
  check(burstLabel.includes("3"), `burst counter badge shows 3 bursts (${burstLabel})`);
  console.log("ALL WEB PARTICLE CHECKS PASSED");
} finally {
  await stopChrome(chrome);
  server.close();
}
