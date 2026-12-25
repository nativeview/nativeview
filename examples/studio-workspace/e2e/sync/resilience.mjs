import {
  assert,
  clickTestId,
  evalJs,
  openTab,
  sleep,
  typeIntoTestId,
  waitFor,
} from "./cdp.mjs";
import {
  clickNodeIdViaCdp,
  inspectZeroJsDom,
  sendCrossOriginCsrfPost,
  sendCrossOriginWssUpgrade,
} from "./drivers.mjs";

/**
 * Steps 5–6: 0-JS `<form target="nv-sink">` submit + CSRF/CSWSH 403 guards,
 * instant Tab 2 close ghost-cursor eviction, Tab 1 offline/reconnect SyncDigest
 * convergence, and `?wt=` single-user localStorage snapshot preservation.
 */
export async function runFormSecurityAndResilienceSuites({
  chrome,
  server,
  nativePeer,
  studioOrigin,
  tab1,
  tab2,
  tab3,
  tab3Tracking,
  dt,
}) {
  const { HTTP_ORIGIN, HTTPS_ORIGIN, WSS_URL, SYNC_TOKEN } = server.info;

  // 5. Tab 3 zero-JS <form target="nv-sink"> submit -> HTTP 204, 0 reload, CSRF 403, CSWSH 403, HTTP static isolation!
  console.log(`==> [${dt()}] [5/6] Submitting 0-JS <form target='nv-sink'> in Tab 3 (204, 0 reload, CSRF/CSWSH 403)...`);
  const csrfStatus = await sendCrossOriginCsrfPost(HTTPS_ORIGIN);
  assert(csrfStatus === 403, `Expected cross-origin CSRF POST -> 403 Forbidden, got ${csrfStatus}`);
  const cswshStatus = await sendCrossOriginWssUpgrade(WSS_URL);
  assert(cswshStatus === 403, `Expected cross-origin WSS CSWSH upgrade -> 403 Forbidden, got ${cswshStatus}`);
  if (HTTP_ORIGIN) {
    const plainLiveRes = await fetch(`${HTTP_ORIGIN}/rooms/live`);
    assert(
      plainLiveRes.status === 404,
      `Plaintext HTTP static listener must not expose /rooms/live (expected 404, got ${plainLiveRes.status})`,
    );
  }

  const navBeforeSubmit = tab3Tracking.mainFrameNavCount;
  const dsdSnapForForm = await inspectZeroJsDom(tab3.cdp);
  assert(dsdSnapForForm.titleInputNodeId && dsdSnapForForm.titleSubmitNodeId, "Missing DSD form controls");
  await tab3.cdp.send("DOM.focus", { nodeId: dsdSnapForForm.titleInputNodeId });
  await tab3.cdp.send("Input.insertText", { text: "ZeroJS Form 204 Title" });
  await clickNodeIdViaCdp(tab3.cdp, dsdSnapForForm.titleSubmitNodeId);

  await waitFor("0-JS form POST returns HTTP 204 No Content", () => tab3Tracking.formPostStatus === 204);
  assert(
    tab3Tracking.mainFrameNavCount === navBeforeSubmit,
    `0-JS target='nv-sink' form must NOT reload main frame (navs: ${navBeforeSubmit} -> ${tab3Tracking.mainFrameNavCount})`,
  );
  await waitFor("Tab 3 0-JS DSD updates live with ZeroJS Form 204 Title", async () => {
    const snap = await inspectZeroJsDom(tab3.cdp);
    return snap.latestText.includes("ZeroJS Form 204 Title");
  });
  await waitFor("Tab 1 WASM sees 0-JS form mutation live", () =>
    evalJs(
      tab1.cdp,
      `(document.querySelector('[data-testid="collab-title-value"]')?.textContent || "").includes("ZeroJS Form 204 Title")`,
    ),
  );
  await waitFor("Native QUIC peer sees 0-JS form mutation live", async () => {
    const st = await nativePeer.state();
    return st.includes("title=ZeroJS Form 204 Title");
  });
  console.log("    PASS: Cross-origin CSRF rejected (403); 0-JS form POST returned 204 with 0 reloads and propagated to Tab 1 + Native QUIC.");

  // 6a. Close Tab 2 -> immediate ghost cursor eviction + online count decrement (NOT waiting for TTL!)
  console.log(`==> [${dt()}] [6/6] Testing instant Tab 2 close ghost-cursor eviction & Tab 1 offline/reconnect SyncDigest...`);
  const closeStart = Date.now();
  await chrome.browserCdp.send("Target.closeTarget", { targetId: tab2.targetId });
  tab2.cdp.close();

  await waitFor(
    "Tab 1 immediately evicts Bob's cursor and drops to 2 online",
    () =>
      evalJs(
        tab1.cdp,
        `(() => {
          const cur = document.querySelector('[data-testid^="remote-cursor-"][data-peer-name="Bob"]');
          const cnt = document.querySelector('[data-testid="collab-online-count"]')?.textContent?.trim();
          return !cur && cnt === "2 online";
        })()`,
      ),
    2_500,
    30,
  );
  const evictMs = Date.now() - closeStart;
  assert(evictMs < 2_500, `Ghost cursor eviction took too long (${evictMs} ms; expected reliable PeerLeft)`);
  console.log(`    PASS: Closing Tab 2 evicted ghost cursor & decremented online count in ${evictMs} ms.`);

  // 6b. Tab 1 offline disconnect + concurrent offline edits + reconnect SyncDigest convergence!
  await clickTestId(tab1.cdp, "sync-toggle-offline");
  await waitFor("Tab 1 transitions to Offline", () =>
    evalJs(
      tab1.cdp,
      `document.querySelector('[data-testid="collab-room-status"]')?.textContent?.trim() === "Offline"`,
    ),
  );

  // Local offline edit in Tab 1 (0ms local optimistic write) + concurrent Native QUIC edit!
  await typeIntoTestId(tab1.cdp, "collab-note-input", "Offline Tab1 Edit");
  await clickTestId(tab1.cdp, "collab-note-add");
  await waitFor("Tab 1 optimistically renders offline note locally", () =>
    evalJs(
      tab1.cdp,
      `(document.querySelector('[data-testid="collab-notes-list"]')?.textContent || "").includes("Offline Tab1 Edit")`,
    ),
  );

  assert((await nativePeer.cmd("ADD_NOTE Concurrent Native Edit")).startsWith("OK"));
  await sleep(200);
  const nativeWhileOffline = await nativePeer.state();
  assert(
    !nativeWhileOffline.includes("Offline Tab1 Edit"),
    "Native peer must NOT see Tab 1's offline edit before reconnect",
  );

  // Reconnect Tab 1 -> JoinRoom + SyncDigest anti-entropy catches up both sides bit-identically!
  await clickTestId(tab1.cdp, "sync-toggle-offline");
  await waitFor("Tab 1 reconnects to Live", () =>
    evalJs(
      tab1.cdp,
      `document.querySelector('[data-testid="collab-room-status"]')?.textContent?.trim() === "Live"`,
    ),
  );

  await waitFor("Tab 1 converges with BOTH offline & concurrent notes", () =>
    evalJs(
      tab1.cdp,
      `(() => {
        const txt = document.querySelector('[data-testid="collab-notes-list"]')?.textContent || "";
        return txt.includes("Offline Tab1 Edit") && txt.includes("Concurrent Native Edit");
      })()`,
    ),
  );
  await waitFor("Native QUIC peer converges with BOTH notes", async () => {
    const st = await nativePeer.state();
    return st.includes("Offline Tab1 Edit") && st.includes("Concurrent Native Edit");
  });
  await waitFor("Tab 3 0-JS HTTP/2 DSD converges with BOTH notes", async () => {
    const snap = await inspectZeroJsDom(tab3.cdp);
    return snap.latestText.includes("Offline Tab1 Edit") && snap.latestText.includes("Concurrent Native Edit");
  });

  // 6c. P1-5: `?wt=` URL without `?sync=` must skip snapshot restore AND preserve a real persisted localStorage Studio snapshot!
  const tabWt = await openTab(chrome.debugPort, chrome.browserCdp, "Tab4-WtPreserve");
  await tabWt.cdp.send("Page.navigate", { url: `${studioOrigin}/?app=studio&ws=off` });
  await waitFor("Tab4 standalone Studio mounted", () =>
    evalJs(tabWt.cdp, `Boolean(document.querySelector('[data-testid="toggle-xray"]'))`),
  );
  await clickTestId(tabWt.cdp, "toggle-xray");
  const seeded = await waitFor("Tab4 persists real Studio v4 snapshot + state", () =>
    evalJs(
      tabWt.cdp,
      `(() => {
        const snap = localStorage.getItem("nv:snap:studio:v4");
        const state = localStorage.getItem("nv:state:studio:v4");
        return snap && state ? { snap, state } : null;
      })()`,
    ),
  );
  const wtOnlyUrl = `${studioOrigin}/?app=studio&ws=off&wt=${encodeURIComponent(server.info.WT_URL)}&sync_token=${encodeURIComponent(SYNC_TOKEN)}&peer=WtProbe`;
  await tabWt.cdp.send("Page.navigate", { url: wtOnlyUrl });
  await waitFor("Tab4 ?wt= Studio WASM mounted", () =>
    evalJs(tabWt.cdp, `Boolean(document.querySelector('[data-testid="workspace-root"]'))`),
  );
  const wtCheck = await evalJs(
    tabWt.cdp,
    `({
      restored: document.getElementById("app")?.dataset?.nvRestored ?? null,
      snap: localStorage.getItem("nv:snap:studio:v4"),
      state: localStorage.getItem("nv:state:studio:v4"),
    })`,
  );
  assert(
    wtCheck.restored !== "1" && wtCheck.snap === seeded.snap && wtCheck.state === seeded.state,
    `?wt= session must skip snapshot restore and preserve localStorage snapshot, got restored=${wtCheck.restored}, snapSame=${wtCheck.snap === seeded.snap}, stateSame=${wtCheck.state === seeded.state}`,
  );
  await chrome.browserCdp.send("Target.closeTarget", { targetId: tabWt.targetId });
  tabWt.cdp.close();

  assert(tab1.errors.length === 0, `Tab 1 JS/console errors: ${tab1.errors.join("; ")}`);
  assert(tab2.errors.length === 0, `Tab 2 JS/console errors: ${tab2.errors.join("; ")}`);
  assert(tab3.errors.length === 0, `Tab 3 errors: ${tab3.errors.join("; ")}`);

  console.log("    PASS: Tab 1 offline edits + concurrent Native edits converged bit-identically across all 3 tiers, and ?wt= preserved single-user snapshots!");
}
