// Live headless Chrome CDP verification of Kitchen Sink's Lottie Vector Animation (`nv.lottie`)
// showcase:
// - Verifies DPR-scaled `<canvas data-nv-decoration>` mounts inside `ks-lottie-player`.
// - Scrubs 0%, 50%, and 100% -> asserts distinct rendered canvas pixels AND 0 Hz rAF idle.
// - Tests Star Burst and Bouncing Orbit presets with visual screenshots.
// - Tests Play/Pause (rAF active while playing, 0 Hz when paused).
// - Tests Once mode at 2x speed -> verifies `on_complete` badge increments and rAF returns to 0 Hz.
// - Tests PingPong and Reduced Motion poster frame (0 Hz rAF idle).
// Usage: node hosts/web-shell/e2e/kitchen_sink/lottie_probe.mjs [out-dir]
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

const out = process.argv[2] || "/tmp/nv-lottie-web";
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
      const el = document.querySelector('[data-testid="ks-lottie-card"]');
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

async function inspectLottieCanvas() {
  return evalJs(
    cdp,
    `(() => {
      const host = document.querySelector('[data-testid="ks-lottie-player"]');
      if (!host) return { found: false, lit: 0, hash: 0 };
      const canvas = host.querySelector('canvas[data-nv-decoration]');
      if (!canvas || canvas.width === 0 || canvas.height === 0) {
        return { found: false, lit: 0, hash: 0, active: host.getAttribute('data-nv-lottie-active') };
      }
      const ctx = canvas.getContext('2d');
      const data = ctx.getImageData(0, 0, canvas.width, canvas.height).data;
      let lit = 0;
      let hash = 0x9e3779b1 >>> 0;
      for (let i = 0; i < data.length; i += 4) {
        const a = data[i + 3];
        if (a > 20) lit++;
        if ((i & 63) === 0) {
          const word = (data[i] | (data[i + 1] << 8) | (data[i + 2] << 16) | (a << 24)) >>> 0;
          hash = (hash + Math.imul(word, 0xc2b2ae3d)) >>> 0;
          hash = Math.imul((hash << 17) | (hash >>> 15), 0x27d4eb2f) >>> 0;
        }
      }
      return {
        found: true,
        w: canvas.width,
        h: canvas.height,
        lit,
        hash,
        active: host.getAttribute('data-nv-lottie-active'),
        frame: host.getAttribute('data-nv-lottie-frame'),
        mode: host.getAttribute('data-nv-lottie'),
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
    "LottieCard mounted",
    () => Boolean(document.querySelector('[data-testid="ks-lottie-card"]')),
    10000
  );

  // Scroll card into view & install rAF counter hook.
  await evalJs(
    cdp,
    `(() => {
      const card = document.querySelector('[data-testid="ks-lottie-card"]');
      if (card) card.scrollIntoView({ block: 'start', behavior: 'instant' });
      window.__nvRafCalls = 0;
      const origRaf = window.requestAnimationFrame.bind(window);
      window.requestAnimationFrame = function(cb) {
        window.__nvRafCalls++;
        return origRaf(cb);
      };
    })()`
  );
  await sleep(160);

  // 1. Verify active Loop playback schedules rAF and paints pixels.
  const activeRafs = await evalJs(cdp, `window.__nvRafCalls`);
  const liveInfo = await inspectLottieCanvas();
  console.log("live loop canvas:", liveInfo, "rafCalls:", activeRafs);
  check(liveInfo.found, "Lottie decoration canvas mounted");
  check(liveInfo.w <= 400 && liveInfo.h <= 400, `Lottie canvas stays bounded to player box (${liveInfo.w}x${liveInfo.h})`);
  check(liveInfo.lit > 500, `Lottie painted visible pixels (${liveInfo.lit})`);
  check(activeRafs > 0, `active Loop playback schedules rAF (${activeRafs})`);

  // 2. Scrub 0%, 50%, 100% -> assert distinct frames + 0 Hz rAF idle!
  await clickElement(cdp, findByTestId("ks-lottie-scrub-0"), "Scrub 0%");
  await sleep(80);
  const s0 = await inspectLottieCanvas();
  console.log("scrub 0%:", s0);
  await shotCard("web-lottie-00-check");

  await clickElement(cdp, findByTestId("ks-lottie-scrub-50"), "Scrub 50%");
  await sleep(80);
  const s50 = await inspectLottieCanvas();
  console.log("scrub 50%:", s50);
  await shotCard("web-lottie-50-check");

  await clickElement(cdp, findByTestId("ks-lottie-scrub-100"), "Scrub 100%");
  await sleep(80);
  const s100 = await inspectLottieCanvas();
  console.log("scrub 100%:", s100);
  await shotCard("web-lottie-100-check");

  check(s0.hash !== s50.hash, `0% (${s0.hash}) and 50% (${s50.hash}) frames visually differ`);
  check(s50.hash !== s100.hash, `50% (${s50.hash}) and 100% (${s100.hash}) frames visually differ`);
  check(s100.active === "0", `scrubbed player reports idle (${s100.active})`);

  await sleep(140);
  await evalJs(cdp, `window.__nvRafCalls = 0;`);
  await sleep(300);
  const scrubRafs = await evalJs(cdp, `window.__nvRafCalls`);
  check(scrubRafs === 0, `scrubbed player idles at 0 Hz rAF (${scrubRafs})`);

  // 3. Switch presets (Star Burst & Bouncing Orbit) at 50% scrub and capture screenshots.
  await clickElement(cdp, findByTestId("ks-lottie-preset-burst"), "Switch to Star Burst");
  await sleep(80);
  const burst = await inspectLottieCanvas();
  console.log("star burst:", burst);
  check(burst.lit > 500 && burst.hash !== s100.hash, "Star Burst preset renders distinct vector art");
  await shotCard("web-lottie-burst");

  await clickElement(cdp, findByTestId("ks-lottie-preset-orbit"), "Switch to Bouncing Orbit");
  await sleep(80);
  const orbit = await inspectLottieCanvas();
  console.log("bouncing orbit:", orbit);
  check(orbit.lit > 500 && orbit.hash !== burst.hash, "Bouncing Orbit preset renders distinct vector art");
  await shotCard("web-lottie-orbit");

  // 4. Test Once mode at 2x speed -> fires on_complete ("Completed: 1") and stops rAF at 0 Hz!
  await clickElement(cdp, findByTestId("ks-lottie-preset-check"), "Return to Trim Checkmark");
  await clickElement(cdp, findByTestId("ks-lottie-speed-2x"), "Set 2x speed");
  await clickElement(cdp, findByTestId("ks-lottie-mode-once"), "Play Once");
  await waitForCondition(
    cdp,
    "Once playback completed and fired on_complete",
    () => (document.querySelector('[data-testid="ks-lottie-complete-count"]')?.textContent || "").includes("1"),
    4000
  );
  await sleep(100);
  await evalJs(cdp, `window.__nvRafCalls = 0;`);
  await sleep(300);
  const afterOnceRafs = await evalJs(cdp, `window.__nvRafCalls`);
  check(afterOnceRafs === 0, `finished Once playback idles at 0 Hz rAF (${afterOnceRafs})`);

  // 5. Test PingPong + Pause -> verify Pause stops rAF at 0 Hz.
  await clickElement(cdp, findByTestId("ks-lottie-mode-pingpong"), "Play PingPong");
  await sleep(120);
  const pingInfo = await inspectLottieCanvas();
  console.log("pingpong:", pingInfo);
  check(pingInfo.mode === "pingpong" && pingInfo.active === "1", `PingPong mode runs actively (${JSON.stringify(pingInfo)})`);
  await clickElement(cdp, findByTestId("ks-lottie-play-pause"), "Pause playback");
  await sleep(80);
  await evalJs(cdp, `window.__nvRafCalls = 0;`);
  await sleep(300);
  const pausedRafs = await evalJs(cdp, `window.__nvRafCalls`);
  check(pausedRafs === 0, `paused playback idles at 0 Hz rAF (${pausedRafs})`);

  // 6. Test Reduced Motion poster frame -> snaps to poster frame and stays 0 Hz.
  await clickElement(cdp, findByTestId("ks-lottie-play-pause"), "Resume playback");
  await sleep(80);
  await clickElement(cdp, findByTestId("ks-lottie-reduced-motion"), "Enable Reduced Motion");
  await sleep(80);
  const rmInfo = await inspectLottieCanvas();
  console.log("reduced motion:", rmInfo);
  check(rmInfo.active === "0", `reduced motion reports idle (${rmInfo.active})`);
  await evalJs(cdp, `window.__nvRafCalls = 0;`);
  await sleep(300);
  const rmRafs = await evalJs(cdp, `window.__nvRafCalls`);
  check(rmRafs === 0, `reduced motion poster idles at 0 Hz rAF (${rmRafs})`);
  await shotCard("web-lottie-reduced-motion");

  console.log("ALL WEB LOTTIE CHECKS PASSED");
} finally {
  await stopChrome(chrome);
  server.close();
}
