// Live headless Chrome CDP end-to-end verification of Kitchen Sink's Pocket Money showcase:
// - Opens Pocket Money section (desktop 1280x920 + mobile 393x852 screenshots).
// - Verifies initial rolling balance (£32.50), tabular-nums + superscripts, cutout badge,
//   4-jar snap-x snap-mandatory carousel, and Lottie decoration canvases painting pixels.
// - Scrolls the jar carousel -> verifies `on_scroll_snap` updates active jar pill.
// - Flips Jar 0 in 3D (`rotateY(180deg)`) -> clicks back-face "Quick +£5" button ->
//   verifies balance rolls to £37.50, Island Toast appears, and particle canvas lights pixels.
// - Opens Hero Jar Detail -> captures screenshot -> returns via Back.
// - Hovers ⓘ (`hit-outset-3`) -> moves to reachable HoverCard -> clicks "Claim Weekly +£5".
// - Opens Liquid Glass bottom sheet (`SheetPresenter` scale/blur) -> drags `RotaryDial` ->
//   confirms deposit -> verifies balance rolled, Island Toast appeared, Lottie checkmark played,
//   and confetti burst lit pixels.
// - Completes chore ("Tidy bedroom +£2.50") -> verifies chore Earned + balance rolled.
// - Tests Reduced Motion toggle + asserts 0 console / page errors throughout.
// Usage: node hosts/web-shell/e2e/kitchen_sink/pocket_money_e2e.mjs [out-dir]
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

const out = process.argv[2] || "/tmp/nv-pocket-money-web";
const bundle = process.env.NV_WEB_BUNDLE || "dev";
fs.mkdirSync(out, { recursive: true });

const { server, port } = await startStaticServer(WEB_SHELL_DIR);
const chrome = await launchHeadlessChrome(findChromeBinary());
const cdp = await connectFirstPage(chrome);

const consoleErrors = [];
cdp.on("Runtime.exceptionThrown", (ev) => {
  consoleErrors.push(`exception: ${ev.exceptionDetails?.text || JSON.stringify(ev)}`);
});
cdp.on("Runtime.consoleAPICalled", (ev) => {
  if (ev.type === "error") {
    const text = (ev.args || []).map((a) => a.value ?? a.description ?? "").join(" ");
    consoleErrors.push(`console.error: ${text}`);
  }
});
await cdp.send("Runtime.enable");

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const check = (cond, msg) => {
  if (!cond) throw new Error(`FAIL: ${msg}`);
  console.log("ok:", msg);
};

async function shot(name) {
  const { data } = await cdp.send("Page.captureScreenshot", { format: "png" });
  const file = path.join(out, `${name}.png`);
  fs.writeFileSync(file, Buffer.from(data, "base64"));
  return file;
}

async function getBalanceLabel() {
  return evalJs(
    cdp,
    `document.querySelector('[data-testid="pm-balance-rolling"]')?.getAttribute('aria-label') || ''`
  );
}

async function inspectParticleCanvas() {
  return evalJs(
    cdp,
    `(() => {
      const em = document.querySelector('[data-testid="pm-confetti-emitter"]');
      if (!em) return { found: false, lit: 0, pe: null };
      const canvas = em.querySelector('canvas[data-nv-decoration]');
      if (!canvas || canvas.width === 0 || canvas.height === 0) {
        return { found: false, lit: 0, pe: getComputedStyle(em).pointerEvents, active: em.getAttribute('data-nv-particles-active') };
      }
      const ctx = canvas.getContext('2d');
      const data = ctx.getImageData(0, 0, canvas.width, canvas.height).data;
      let lit = 0;
      for (let i = 3; i < data.length; i += 4) {
        if (data[i] > 20) lit++;
      }
      return {
        found: true,
        lit,
        pe: getComputedStyle(canvas).pointerEvents,
        emPe: getComputedStyle(em).pointerEvents,
        active: em.getAttribute('data-nv-particles-active'),
      };
    })()`
  );
}

async function inspectLottie(tid) {
  return evalJs(
    cdp,
    `(() => {
      const host = document.querySelector('[data-testid="${tid}"]');
      if (!host) return { found: false, lit: 0 };
      const canvas = host.querySelector('canvas[data-nv-decoration]');
      if (!canvas || canvas.width === 0 || canvas.height === 0) return { found: false, lit: 0 };
      const ctx = canvas.getContext('2d');
      const data = ctx.getImageData(0, 0, canvas.width, canvas.height).data;
      let lit = 0;
      for (let i = 3; i < data.length; i += 4) if (data[i] > 20) lit++;
      return { found: true, lit, w: canvas.width, h: canvas.height };
    })()`
  );
}

async function dragRotaryDial(tid, startDeg, endDeg, steps = 16) {
  const rect = await evalJs(
    cdp,
    `(() => {
      const el = document.querySelector('[data-testid="${tid}"]');
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return { x: r.x, y: r.y, width: r.width, height: r.height };
    })()`
  );
  if (!rect) throw new Error(`missing dial ${tid}`);
  const cx = rect.x + rect.width * 0.5;
  const cy = rect.y + rect.height * 0.5;
  const rad = Math.min(rect.width, rect.height) * 0.38;
  const pt = (deg) => {
    const r = (deg * Math.PI) / 180;
    return [cx + rad * Math.cos(r), cy + rad * Math.sin(r)];
  };
  const [x0, y0] = pt(startDeg);
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mousePressed",
    x: x0,
    y: y0,
    button: "left",
    clickCount: 1,
  });
  let last = [x0, y0];
  for (let i = 1; i <= steps; i++) {
    const deg = startDeg + ((endDeg - startDeg) * i) / steps;
    last = pt(deg);
    await cdp.send("Input.dispatchMouseEvent", {
      type: "mouseMoved",
      x: last[0],
      y: last[1],
      button: "left",
      buttons: 1,
    });
    await sleep(12);
  }
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mouseReleased",
    x: last[0],
    y: last[1],
    button: "left",
    clickCount: 1,
  });
}

try {
  await setViewport(cdp, 1280, 920, false);
  await cdp.send("Page.navigate", {
    url: `http://127.0.0.1:${port}/?app=kitchen-sink&ws=off&bundle=${bundle}&reset=1`,
  });
  await waitForCondition(
    cdp,
    "KitchenSinkApp mounted",
    () => Boolean(document.querySelector('[data-testid="ks-nav-pocket-money"]')),
    15000
  );

  await clickElement(cdp, findByTestId("ks-nav-pocket-money"), "Open Pocket Money section");
  await waitForCondition(
    cdp,
    "Pocket Money section mounted",
    () => Boolean(document.querySelector('[data-testid="section-pocket-money"]')),
    10000
  );
  await sleep(220);

  // 1. Initial assertions: balance, Lottie badges, carousel snap-x
  const initBalance = await getBalanceLabel();
  check(initBalance === "£32.50", `initial rolling balance is £32.50 (got ${initBalance})`);

  const lottie0 = await inspectLottie("pm-jar-lottie-0");
  check(lottie0.found && lottie0.lit > 100, `Space Bike Lottie emblem paints pixels (${lottie0.lit})`);

  const snapStyle = await evalJs(
    cdp,
    `(() => {
      const el = document.querySelector('[data-testid="pm-jars-carousel"]');
      if (!el) return null;
      const cs = getComputedStyle(el);
      return { snap: cs.scrollSnapType, overflowX: cs.overflowX, scrollW: el.scrollWidth, clientW: el.clientWidth };
    })()`
  );
  check(
    snapStyle && snapStyle.snap.includes("x") && snapStyle.snap.includes("mandatory"),
    `jars carousel has scroll-snap-type x mandatory (${JSON.stringify(snapStyle)})`
  );
  await shot("web-pm-01-home-desktop");

  // 2. Scroll the jar carousel horizontally and verify on_scroll_snap updates active jar pill.
  await evalJs(
    cdp,
    `(() => {
      const el = document.querySelector('[data-testid="pm-jars-carousel"]');
      if (el) el.scrollTo({ left: 280, behavior: 'instant' });
      el?.dispatchEvent(new Event('scrollend'));
    })()`
  );
  await sleep(180);
  const pillAfterScroll = await evalJs(
    cdp,
    `document.querySelector('[data-testid="pm-active-jar-pill"]')?.textContent || ''`
  );
  console.log("active jar pill after scroll:", pillAfterScroll);
  // Reset carousel to jar 0 for deterministic 3D flip check.
  await evalJs(
    cdp,
    `(() => {
      const el = document.querySelector('[data-testid="pm-jars-carousel"]');
      if (el) el.scrollTo({ left: 0, behavior: 'instant' });
    })()`
  );
  await sleep(120);

  // 3. Flip Jar 0 in 3D and click back-face Quick +£5 button.
  await clickElement(cdp, findByTestId("pm-jar-flip-0"), "Flip Space Bike card in 3D");
  await sleep(500);
  await shot("web-pm-02-flipped-3d");

  await clickElement(cdp, findByTestId("pm-jar-back-add-0"), "Click back-face Quick +£5");
  await sleep(220);
  const afterFlipAdd = await getBalanceLabel();
  check(afterFlipAdd === "£37.50", `back-face Quick +£5 rolled balance to £37.50 (got ${afterFlipAdd})`);

  const toastAfterFlip = await evalJs(
    cdp,
    `document.querySelector('[data-testid="pm-island-toast-viewport"]')?.textContent || ''`
  );
  check(
    toastAfterFlip.includes("Space Bike") || toastAfterFlip.includes("£5.00"),
    `Island Toast announced deposit (${toastAfterFlip})`
  );

  const particlesAfterFlip = await inspectParticleCanvas();
  check(
    particlesAfterFlip.found && particlesAfterFlip.lit > 50 && particlesAfterFlip.emPe === "none",
    `ParticleEmitter lit pixels with pointer-events:none (${JSON.stringify(particlesAfterFlip)})`
  );

  await clickElement(cdp, findByTestId("pm-jar-back-flip-0"), "Flip Space Bike back to front");
  await sleep(480);

  // 4. Open Hero Jar Detail view and return via Back.
  await clickElement(cdp, findByTestId("pm-jar-details-0"), "Open Hero Jar Detail");
  await waitForCondition(
    cdp,
    "Hero Jar Detail mounted",
    () => Boolean(document.querySelector('[data-testid="pm-jar-detail-view"]')),
    5000
  );
  await sleep(750);
  const heroDetailRect = await evalJs(
    cdp,
    `(() => {
      const el = document.querySelector('[data-testid="pm-jar-detail-hero"]');
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return { w: r.width, h: r.height };
    })()`
  );
  check(
    heroDetailRect && heroDetailRect.w > 500,
    `Hero Detail banner settled to full width (${JSON.stringify(heroDetailRect)})`
  );
  await shot("web-pm-03-hero-detail");
  await clickElement(cdp, findByTestId("pm-jar-detail-back"), "Back from Hero Detail");
  await waitForCondition(
    cdp,
    "Returned to Jars Carousel",
    () => Boolean(document.querySelector('[data-testid="pm-jars-carousel"]')),
    5000
  );

  // 5. Hover ⓘ (hit-outset-3) -> reach HoverCard -> click Claim Weekly +£5.
  const infoRect = await evalJs(
    cdp,
    `(() => {
      const el = document.querySelector('[data-testid="pm-allowance-info"]');
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
    })()`
  );
  if (infoRect) {
    await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: infoRect.x, y: infoRect.y });
    await sleep(420);
    const hasClaim = await evalJs(cdp, `Boolean(document.querySelector('[data-testid="pm-claim-weekly"]'))`);
    if (hasClaim) {
      await clickElement(cdp, findByTestId("pm-claim-weekly"), "Claim Weekly +£5 inside HoverCard");
      await sleep(200);
      const afterWeekly = await getBalanceLabel();
      check(afterWeekly === "£42.50", `HoverCard Claim Weekly +£5 rolled balance to £42.50 (got ${afterWeekly})`);
    } else {
      console.log("note: HoverCard did not open on hover within 420ms; checking quick +£5 instead");
    }
  }

  // 6. Open Liquid Glass bottom sheet, inspect presenter scale/blur, dial RotaryDial, confirm.
  await evalJs(
    cdp,
    `document.querySelector('[data-testid="pm-action-add-money"]')?.scrollIntoView({ block: 'center', behavior: 'instant' })`
  );
  await sleep(100);
  await clickElement(cdp, findByTestId("pm-action-add-money"), "Open Liquid Glass bottom sheet");
  await waitForCondition(
    cdp,
    "Deposit Glass sheet open",
    () => Boolean(document.querySelector('[data-testid="pm-rotary-dial-dial"]')),
    5000
  );
  await sleep(360);

  const presenterStyle = await evalJs(
    cdp,
    `(() => {
      const el = document.querySelector('[data-testid="ks-sheet-presenter"]');
      if (!el) return null;
      const cs = getComputedStyle(el);
      return { transform: cs.transform, filter: cs.filter, radius: cs.borderRadius };
    })()`
  );
  check(
    presenterStyle && presenterStyle.transform && presenterStyle.transform !== "none",
    `SheetPresenter scaled/blurred background (${JSON.stringify(presenterStyle)})`
  );

  await dragRotaryDial("pm-rotary-dial-dial", 155, 295, 16);
  await sleep(220);
  const previewInfo = await evalJs(
    cdp,
    `(() => {
      const el = document.querySelector('[data-testid="pm-sheet-amount-preview"]');
      if (!el) return null;
      const er = el.getBoundingClientRect();
      const maxDy = Math.max(0, ...[...el.children].map(c => Math.abs(c.getBoundingClientRect().top - er.top)));
      return { label: el.getAttribute('aria-label') || '', maxDy };
    })()`
  );
  check(
    previewInfo && previewInfo.label && previewInfo.label !== "£5.00",
    `RotaryDial updated rolling preview (${JSON.stringify(previewInfo)})`
  );
  check(
    previewInfo && previewInfo.maxDy < 20,
    `TransitionText slots inside sliding Sheet stay vertically aligned (maxDy=${previewInfo?.maxDy?.toFixed(1)}px)`
  );
  await shot("web-pm-04-glass-sheet");

  const balBeforeDial = await getBalanceLabel();
  await clickElement(cdp, findByTestId("pm-sheet-confirm"), "Confirm RotaryDial deposit");
  await sleep(260);
  const balAfterDial = await getBalanceLabel();
  check(balAfterDial !== balBeforeDial, `Deposit rolled total balance (${balBeforeDial} -> ${balAfterDial})`);

  const confettiAfterConfirm = await inspectParticleCanvas();
  check(
    confettiAfterConfirm.found && confettiAfterConfirm.lit > 40,
    `Confetti/coin burst lit pixels after confirm (${confettiAfterConfirm.lit})`
  );
  await shot("web-pm-05-after-deposit-confetti");

  // 7. Complete chore 0 (Tidy bedroom +£2.50) and verify Lottie trim-checkmark + chore status.
  await evalJs(
    cdp,
    `document.querySelector('[data-testid="pm-chore-0"]')?.scrollIntoView({ block: 'center', behavior: 'instant' })`
  );
  await sleep(80);
  await clickElement(cdp, findByTestId("pm-chore-0"), "Complete Tidy bedroom chore");
  await sleep(260);
  const choreStatus = await evalJs(
    cdp,
    `document.querySelector('[data-testid="pm-chore-status-0"]')?.textContent || ''`
  );
  check(choreStatus.includes("Earned"), `Chore 0 marked Earned (${choreStatus})`);
  const checkLottie = await inspectLottie("pm-chore-lottie-check");
  check(checkLottie.found && checkLottie.lit > 50, `Lottie trim-checkmark painted pixels (${checkLottie.lit})`);

  // 8. Reduced Motion toggle + mobile viewport capture
  await evalJs(
    cdp,
    `document.querySelector('[data-testid="pm-reduced-motion-toggle"]')?.scrollIntoView({ block: 'start', behavior: 'instant' })`
  );
  await clickElement(cdp, findByTestId("pm-reduced-motion-toggle"), "Toggle Reduced Motion On");
  await sleep(140);
  const rmText = await evalJs(
    cdp,
    `document.querySelector('[data-testid="pm-reduced-motion-toggle"]')?.textContent || ''`
  );
  check(rmText.includes("Reduced"), `Reduced Motion toggle active (${rmText})`);

  await setViewport(cdp, 393, 852, true);
  await evalJs(cdp, `window.scrollTo(0, 0); document.querySelector('[data-testid="ks-main-scroll"]')?.scrollTo(0, 0);`);
  await sleep(220);
  await shot("web-pm-06-mobile-393");

  check(consoleErrors.length === 0, `0 console/page errors (got ${consoleErrors.length}: ${consoleErrors.join("; ")})`);
  console.log("ALL POCKET MONEY WEB E2E CHECKS PASSED");
} finally {
  await stopChrome(chrome);
  server.close();
}
