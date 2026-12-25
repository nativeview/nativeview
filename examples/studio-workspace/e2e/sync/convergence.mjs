import {
  assert,
  clickTestId,
  evalJs,
  openTab,
  saveScreenshot,
  sleep,
  typeIntoTestId,
  waitFor,
} from "./cdp.mjs";
import { getAttr, inspectZeroJsDom, walkDomNodes } from "./drivers.mjs";

/**
 * Steps 1–4: Boot Tab 1 (Alice) & Tab 2 (Bob) over TLS WSS, open Tab 3 with JS disabled
 * over HTTP/2 DSD, verify bidirectional 3-tier CRDT convergence, and test live remote
 * cursors + 30 Hz 0-JS DSD cursor guard.
 */
export async function runConvergenceAndCursorSuites({
  chrome,
  server,
  nativePeer,
  studioOrigin,
  screenshotDir,
  dt,
}) {
  const { LIVE_DSD_URL, WSS_URL, SYNC_TOKEN } = server.info;

  // 1. Open Tab 1 (Alice WASM) and Tab 2 (Bob WASM) over real loopback TLS WSS
  const tab1 = await openTab(chrome.debugPort, chrome.browserCdp, "Tab1-Alice");
  const tab2 = await openTab(chrome.debugPort, chrome.browserCdp, "Tab2-Bob");

  const url1 = `${studioOrigin}/?app=studio&ws=off&sync=${encodeURIComponent(WSS_URL)}&sync_token=${encodeURIComponent(SYNC_TOKEN)}&peer=Alice`;
  const url2 = `${studioOrigin}/?app=studio&ws=off&sync=${encodeURIComponent(WSS_URL)}&sync_token=${encodeURIComponent(SYNC_TOKEN)}&peer=Bob`;

  console.log(`==> [${dt()}] [1/6] Booting Tab 1 (Alice) & Tab 2 (Bob) Browser WASM over TLS WSS...`);
  await tab1.cdp.send("Page.navigate", { url: url1 });
  await tab2.cdp.send("Page.navigate", { url: url2 });

  for (const [label, tab] of [
    ["Tab1", tab1],
    ["Tab2", tab2],
  ]) {
    try {
      await waitFor(`${label} connected with 3 online peers (Alice, Bob, NativeRust)`, async () => {
        return evalJs(
          tab.cdp,
          `(() => {
            const st = document.querySelector('[data-testid="collab-room-status"]')?.textContent?.trim();
            const cnt = document.querySelector('[data-testid="collab-online-count"]')?.textContent?.trim();
            return st === "Live" && cnt === "3 online";
          })()`,
        );
      });
    } catch (err) {
      const diag = await evalJs(
        tab.cdp,
        `({
          st: document.querySelector('[data-testid="collab-room-status"]')?.textContent?.trim() ?? null,
          cnt: document.querySelector('[data-testid="collab-online-count"]')?.textContent?.trim() ?? null,
          roster: document.querySelector('[data-testid="collab-peer-roster"]')?.textContent?.trim() ?? null,
          bodyLen: document.body?.innerHTML?.length ?? 0,
          href: location.href,
        })`,
      ).catch((e) => ({ evalErr: String(e) }));
      const natSt = await nativePeer.state().catch((e) => String(e));
      throw new Error(
        `${err.message}\n  ${label} diag=${JSON.stringify(diag)}\n  tab1.errors=${JSON.stringify(tab1.errors)}\n  tab2.errors=${JSON.stringify(tab2.errors)}\n  native=${natSt}\n  server.stderr=${server.stderr()}`,
      );
    }
  }
  console.log("    PASS: Tab 1 (Alice), Tab 2 (Bob), and Native Rust QUIC peer all connected (3 online).");

  // 2. Open Tab 3 with JavaScript DISABLED via CDP and navigate to HTTP/2 DSD endpoint!
  console.log(`==> [${dt()}] [2/6] Opening Tab 3 with JavaScript DISABLED over real TLS HTTP/2 DSD...`);
  const tab3 = await openTab(chrome.debugPort, chrome.browserCdp, "Tab3-ZeroJS-H2");
  await tab3.cdp.send("Emulation.setScriptExecutionDisabled", { value: true });

  const tab3Tracking = {
    liveRespProtocol: null,
    liveRespStatus: null,
    formPostStatus: null,
    mainFrameNavCount: 0,
    mainFrameId: null,
  };

  tab3.cdp.on("Network.responseReceived", (ev) => {
    const u = ev.response?.url || "";
    if (u.endsWith("/rooms/live")) {
      tab3Tracking.liveRespProtocol = ev.response.protocol;
      tab3Tracking.liveRespStatus = ev.response.status;
    } else if (u.includes("/rooms/update-title")) {
      tab3Tracking.formPostStatus = ev.response.status;
    }
  });
  tab3.cdp.on("Page.frameNavigated", (ev) => {
    if (!ev.frame?.parentId) {
      tab3Tracking.mainFrameId = ev.frame.id;
      tab3Tracking.mainFrameNavCount += 1;
    }
  });

  await tab3.cdp.send("Page.navigate", { url: LIVE_DSD_URL });
  const dsdInitial = await waitFor("Tab 3 0-JS HTTP/2 DSD shadow DOM ready", async () => {
    const snap = await inspectZeroJsDom(tab3.cdp);
    return snap.hasShadowRoot && snap.hasSinkIframe && snap.titleInputNodeId && snap.titleSubmitNodeId
      ? snap
      : null;
  });
  assert(tab3Tracking.liveRespStatus === 200, `Expected HTTP 200 for /rooms/live, got ${tab3Tracking.liveRespStatus}`);
  assert(tab3Tracking.liveRespProtocol === "h2", `Expected HTTP/2 (h2) for /rooms/live, got ${tab3Tracking.liveRespProtocol}`);
  assert(!dsdInitial.hasScriptTag, "0-JS DSD document MUST contain zero <script> tags");
  assert(
    dsdInitial.latestText.includes("3 online"),
    `Expected Tab 3 DSD to show 3 online peers, got: ${dsdInitial.latestText}`,
  );
  console.log(
    `    PASS: Tab 3 loaded over HTTP/2 (${tab3Tracking.liveRespProtocol}) with JS disabled, DSD shadowroot=open, iframe nv-sink present, 0 <script> tags.`,
  );

  // 3. Bidirectional 3-tier edits: Tab 1 (WASM) -> Tab 2 (WASM) + Native QUIC + Tab 3 (0-JS DSD), then Native -> All!
  console.log(`==> [${dt()}] [3/6] Verifying live 3-tier CRDT convergence (WASM <-> Native QUIC <-> 0-JS HTTP/2 DSD)...`);
  await typeIntoTestId(tab1.cdp, "collab-title-input", "Three-Tier Live Sync");
  await clickTestId(tab1.cdp, "collab-title-save");
  await typeIntoTestId(tab1.cdp, "collab-note-input", "From WASM Tab 1");
  await clickTestId(tab1.cdp, "collab-note-add");

  await waitFor("Tab 2 WASM sees Tab 1 edits", () =>
    evalJs(
      tab2.cdp,
      `(() => {
        const t = document.querySelector('[data-testid="collab-title-value"]')?.textContent || "";
        const n = document.querySelector('[data-testid="collab-notes-list"]')?.textContent || "";
        return t.includes("Three-Tier Live Sync") && n.includes("From WASM Tab 1");
      })()`,
    ),
  );
  await waitFor("Native QUIC peer sees Tab 1 edits", async () => {
    const st = await nativePeer.state();
    return st.includes("title=Three-Tier Live Sync") && st.includes("From WASM Tab 1");
  });
  const dsdAfterWasm = await waitFor("Tab 3 0-JS DSD streams Tab 1 edits live", async () => {
    const snap = await inspectZeroJsDom(tab3.cdp);
    return snap.latestText.includes("Three-Tier Live Sync") && snap.latestText.includes("From WASM Tab 1")
      ? snap
      : null;
  });
  assert(
    dsdAfterWasm.latestBox && dsdAfterWasm.latestBox.width > 0 && dsdAfterWasm.latestBox.height > 0,
    `Tab 3 live DSD output slot must have non-zero box: ${JSON.stringify(dsdAfterWasm.latestBox)}`,
  );
  assert(
    dsdAfterWasm.supersededVisibleCount === 0,
    `Superseded DSD slots must be hidden via :has(~ ...), found ${dsdAfterWasm.supersededVisibleCount} visible`,
  );

  // Native Rust QUIC peer edits -> Tab 1, Tab 2, Tab 3 all converge!
  assert((await nativePeer.cmd("SET_TITLE Native QUIC Sync")).startsWith("OK"));
  assert((await nativePeer.cmd("ADD_NOTE From Native QUIC")).startsWith("OK"));

  for (const [label, tab] of [
    ["Tab1", tab1],
    ["Tab2", tab2],
  ]) {
    await waitFor(`${label} WASM sees Native QUIC edits`, () =>
      evalJs(
        tab.cdp,
        `(() => {
          const t = document.querySelector('[data-testid="collab-title-value"]')?.textContent || "";
          const n = document.querySelector('[data-testid="collab-notes-list"]')?.textContent || "";
          return t.includes("Native QUIC Sync") && n.includes("From Native QUIC");
        })()`,
      ),
    );
  }
  await waitFor("Tab 3 0-JS DSD streams Native QUIC edits live", async () => {
    const snap = await inspectZeroJsDom(tab3.cdp);
    return snap.latestText.includes("Native QUIC Sync") && snap.latestText.includes("From Native QUIC");
  });
  console.log("    PASS: Bidirectional edits converged live across Tab 1, Tab 2, Native QUIC, and Tab 3 (0-JS DSD).");

  // 4. Live Remote Cursor Overlay + getBoundingClientRect() + 30 Hz 0-JS Cursor Guard + Screenshots!
  console.log(`==> [${dt()}] [4/6] Testing live remote cursors, getBoundingClientRect(), & 30 Hz 0-JS DSD cursor guard...`);
  const targetX1 = 420;
  const targetY1 = 310;
  const targetX2 = 640;
  const targetY2 = 380;

  await tab1.cdp.send("Input.dispatchMouseEvent", {
    type: "mouseMoved",
    x: targetX1,
    y: targetY1,
    buttons: 0,
  });
  await tab2.cdp.send("Input.dispatchMouseEvent", {
    type: "mouseMoved",
    x: targetX2,
    y: targetY2,
    buttons: 0,
  });

  const rectInTab2 = await waitFor("Tab 2 renders Alice's cursor at (420, 310)", () =>
    evalJs(
      tab2.cdp,
      `(() => {
        const el = document.querySelector('[data-testid^="remote-cursor-"][data-peer-name="Alice"]');
        if (!el) return null;
        const r = el.getBoundingClientRect();
        if (!(r.width > 0 && r.height > 0)) return null;
        if (Math.abs(r.left - ${targetX1}) > 4 || Math.abs(r.top - ${targetY1}) > 4) return null;
        return { left: r.left, top: r.top, width: r.width, height: r.height, text: el.textContent };
      })()`,
    ),
  );
  assert(
    Math.abs(rectInTab2.left - targetX1) <= 4 && Math.abs(rectInTab2.top - targetY1) <= 4,
    `Tab 2 remote cursor rect mismatch: expected (${targetX1}, ${targetY1}), got ${JSON.stringify(rectInTab2)}`,
  );

  // P1-2: Remote cursor pills must have `pointer-events: none` and pass clicks/hover straight through!
  const cursorPassThrough = await evalJs(
    tab2.cdp,
    `(() => {
      const el = document.querySelector('[data-testid^="remote-cursor-"][data-peer-name="Alice"]');
      if (!el) return null;
      const r = el.getBoundingClientRect();
      const pe = getComputedStyle(el).pointerEvents;
      const hit = document.elementFromPoint(r.left + Math.min(8, r.width / 2), r.top + Math.min(8, r.height / 2));
      return {
        pointerEvents: pe,
        intercepted: Boolean(hit && (hit === el || el.contains(hit))),
        hitTag: hit ? hit.tagName : null,
      };
    })()`,
  );
  assert(
    cursorPassThrough && cursorPassThrough.pointerEvents === "none" && !cursorPassThrough.intercepted,
    `Remote cursor pill must pass pointer events through, got ${JSON.stringify(cursorPassThrough)}`,
  );

  const rectInTab1 = await waitFor("Tab 1 renders Bob's cursor at (640, 380)", () =>
    evalJs(
      tab1.cdp,
      `(() => {
        const el = document.querySelector('[data-testid^="remote-cursor-"][data-peer-name="Bob"]');
        if (!el) return null;
        const r = el.getBoundingClientRect();
        if (!(r.width > 0 && r.height > 0)) return null;
        if (Math.abs(r.left - ${targetX2}) > 4 || Math.abs(r.top - ${targetY2}) > 4) return null;
        return { left: r.left, top: r.top, width: r.width, height: r.height, text: el.textContent };
      })()`,
    ),
  );
  assert(
    Math.abs(rectInTab1.left - targetX2) <= 4 && Math.abs(rectInTab1.top - targetY2) <= 4,
    `Tab 1 remote cursor rect mismatch: expected (${targetX2}, ${targetY2}), got ${JSON.stringify(rectInTab1)}`,
  );

  await waitFor("Native QUIC peer receives remote cursors", async () => {
    const st = await nativePeer.state();
    return st.includes("Alice:420.0,310.0") && st.includes("Bob:640.0,380.0");
  });

  await saveScreenshot(tab1.cdp, screenshotDir, "studio-tab1-multiplayer-desktop.png");
  {
    const { root } = await tab3.cdp.send("DOM.getDocument", { depth: -1, pierce: true });
    let rootNodeId = null;
    walkDomNodes(root, (n) => {
      if (!rootNodeId && getAttr(n, "data-testid") === "studio-live-room-root") {
        rootNodeId = n.nodeId;
      }
    });
    assert(rootNodeId, "Tab 3 missing studio-live-room-root");
    const { model } = await tab3.cdp.send("DOM.getBoxModel", { nodeId: rootNodeId });
    assert(
      model.height >= 850,
      `Tab 3 studio-live-room-root must fill the 860px viewport height (no bottom white band), got ${model.width}x${model.height}`,
    );
  }
  await saveScreenshot(tab3.cdp, screenshotDir, "studio-tab3-zerojs-dsd.png");

  // 30 Hz pointer burst in Tab 1 -> Tab 2 follows smoothly with 0 CSS rule leaks, Tab 3 gets 0 DSD slots!
  await sleep(150);
  const rulesBeforeBurst = await evalJs(tab2.cdp, `window.__nvController.stylesheet_rule_count()`);
  assert(
    typeof rulesBeforeBurst === "number" && rulesBeforeBurst > 0,
    `Expected positive stylesheet_rule_count(), got ${rulesBeforeBurst}`,
  );
  const dsdBeforeBurst = await inspectZeroJsDom(tab3.cdp);
  for (let step = 1; step <= 20; step++) {
    const bx = 300 + step * 18;
    const by = 260 + step * 9;
    await tab1.cdp.send("Input.dispatchMouseEvent", {
      type: "mouseMoved",
      x: bx,
      y: by,
      buttons: 0,
    });
    await sleep(33);
  }
  const finalBurstX = 300 + 20 * 18;
  const finalBurstY = 260 + 20 * 9;
  await waitFor(`Tab 2 cursor follows 30 Hz burst to (${finalBurstX}, ${finalBurstY})`, () =>
    evalJs(
      tab2.cdp,
      `(() => {
        const el = document.querySelector('[data-testid^="remote-cursor-"][data-peer-name="Alice"]');
        if (!el) return false;
        const r = el.getBoundingClientRect();
        return Math.abs(r.left - ${finalBurstX}) <= 4 && Math.abs(r.top - ${finalBurstY}) <= 4;
      })()`,
    ),
  );
  await sleep(200);
  const rulesAfterBurst = await evalJs(tab2.cdp, `window.__nvController.stylesheet_rule_count()`);
  assert(
    rulesAfterBurst === rulesBeforeBurst,
    `30 Hz remote cursor moves leaked dynamic CSS rules: ${rulesBeforeBurst} -> ${rulesAfterBurst}`,
  );
  const dsdAfterBurst = await inspectZeroJsDom(tab3.cdp);
  assert(
    dsdAfterBurst.outputSlotCount === dsdBeforeBurst.outputSlotCount,
    `0-JS DSD cursor guard violated! Slots grew from ${dsdBeforeBurst.outputSlotCount} to ${dsdAfterBurst.outputSlotCount} during 30 Hz pointer burst`,
  );
  console.log(
    `    PASS: Cursors matched getBoundingClientRect() <=4px, passed elementFromPoint through, leaked 0 CSS rules (${rulesAfterBurst}), and caused 0 DSD updates on Tab 3 (slots=${dsdAfterBurst.outputSlotCount}).`,
  );

  return { tab1, tab2, tab3, tab3Tracking };
}
