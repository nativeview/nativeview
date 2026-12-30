/**
 * Suites [6/7] & [7/7]: Live `nv pair` Binary WebSocket Thin-Client and
 * Option 5 Hybrid CSS, Semantic SSR, Zero-Flicker Hydration, Hostile CommandBuffers,
 * and Track 2A Live Chrome DOM Behavioral Probe.
 */

import { evalJs } from "../cdp.mjs";
import {
  assertIncludes,
  clickElement,
  ensurePairArtifacts,
  findByTestId,
  launchPairServer,
  stopChildProcess,
  typeIntoInput,
  waitForCondition,
} from "../helpers.mjs";

export async function runPairAndSsrSuites({ cdp, baseUrl, setPairServer }) {
  // =========================================================================
  // 6. Live `nv pair` Binary WebSocket Thin-Client (`?pair=ws://...&token=...`)
  // =========================================================================
  console.log("==> [6/7] Testing Live nv pair Binary WebSocket Thin-Client (?pair=ws://...&token=...)...");
  const { nvBin, kitchenSinkDylib } = ensurePairArtifacts();
  let pairServer = null;
  try {
    pairServer = await launchPairServer(nvBin, kitchenSinkDylib);
    setPairServer(pairServer);
    assertIncludes(pairServer.stdout, "nv://pair?", "nv pair stdout URI");
    assertIncludes(
      pairServer.stdout,
      `?pair=${pairServer.wsUrl}&token=${pairServer.token}`,
      "nv pair stdout browser query"
    );
    console.log(
      `    Spawned nv pair (ws=${pairServer.wsUrl}, udp=${pairServer.udpAddr}, tcp=${pairServer.tcpAddr})`
    );

    const pairPageUrl = `${baseUrl}/?pair=${encodeURIComponent(pairServer.wsUrl)}&token=${encodeURIComponent(pairServer.token)}`;
    await cdp.send("Page.navigate", { url: pairPageUrl });
    await waitForCondition(cdp, "dev bundle loaded for ?pair=", () => window.__nvBundle === "dev");

    await waitForCondition(
      cdp,
      "Live paired thin-client connected with ZERO local WASM app and rendered Kitchen Sink Count: 0",
      () => {
        const host = window.__nvPairHost;
        const status = document.getElementById("nv-status");
        const app = document.getElementById("app");
        const text = app?.innerText || "";
        return (
          window.__nvController === undefined &&
          Boolean(host) &&
          host.is_connected() &&
          host.frames_received() >= 1 &&
          status?.dataset.state === "connected" &&
          status?.dataset.pairConnected === "true" &&
          app?.dataset.nvMode === "paired" &&
          text.includes("NV Kitchen Sink") &&
          text.includes("Count: 0") &&
          text.includes("Increment +") &&
          text.includes("Reset")
        );
      }
    );

    // Click Increment + twice -> live EventBatch -> Rust KitchenSinkModule -> NvWireFrame delta -> DOM.
    await clickElement(cdp, findByTestId("ks-counter-inc"), "Paired Increment + (1st click)");
    await waitForCondition(
      cdp,
      "Paired Kitchen Sink incremented to Count: 1 over live binary WebSocket",
      () => (document.getElementById("app")?.innerText || "").includes("Count: 1")
    );

    await clickElement(cdp, findByTestId("ks-counter-inc"), "Paired Increment + (2nd click)");
    await waitForCondition(
      cdp,
      "Paired Kitchen Sink incremented to Count: 2 over live binary WebSocket",
      () =>
        (document.getElementById("app")?.innerText || "").includes("Count: 2") &&
        Number(window.__nvPairHost?.frames_received() || 0) >= 3
    );

    // Click Reset -> verify Count: 0 round-trip.
    await clickElement(cdp, findByTestId("ks-counter-reset"), "Paired Reset");
    await waitForCondition(
      cdp,
      "Paired Kitchen Sink reset to Count: 0 over live binary WebSocket",
      () => (document.getElementById("app")?.innerText || "").includes("Count: 0")
    );

    const pairStats = await evalJs(
      cdp,
      `(() => ({
        sessionId: window.__nvPairHost?.session_id(),
        framesReceived: Number(window.__nvPairHost?.frames_received() || 0),
        nodeCount: Number(window.__nvPairHost?.node_count() || 0),
        statusText: document.getElementById('nv-status')?.textContent,
        pairState: document.getElementById('nv-status')?.dataset.pairState,
      }))()`
    );
    console.log(
      `    PASS Live nv pair Thin-Client (session=${pairStats.sessionId}, frames=${pairStats.framesReceived}, nodes=${pairStats.nodeCount}, Count: 0 -> 1 -> 2 -> 0, status="${pairStats.statusText}")`
    );

    // Gracefully disconnect before terminating the nv pair subprocess so Chrome logs no close error.
    await evalJs(cdp, `window.__nvPairHost?.disconnect(); true`);
    await cdp.send("Page.navigate", { url: "about:blank" });
  } finally {
    await stopChildProcess(pairServer?.proc);
    pairServer = null;
    setPairServer(null);
  }

  // =========================================================================
  // 7. Option 5 Hybrid CSS + Semantic SSR + Zero-Flicker Hydration + Progressive Islands
  // =========================================================================
  console.log("==> [7/7] Testing Option 5 Hybrid CSS, Semantic SSR & Zero-Flicker Hydration (?app=studio&ws=off&ssr=1)...");
  await cdp.send("Page.navigate", { url: `${baseUrl}/?app=studio&ws=off&ssr=1` });
  await waitForCondition(cdp, "production studio bundle loaded for ?ssr=1", () => window.__nvBundle === "studio");

  await waitForCondition(
    cdp,
    "StudioWorkspaceApp hydrated over SSR DOM with 0 mismatches",
    () => {
      const ctrl = window.__nvController;
      const text = document.getElementById("app")?.innerText || "";
      return (
        Boolean(ctrl) &&
        ctrl.is_hydrated() &&
        Boolean(window.__nvSsrPreHydrate) &&
        text.includes("AETHER") &&
        text.includes("AET-101")
      );
    }
  );

  const hydrateStats = await evalJs(
    cdp,
    `(() => {
      const ctrl = window.__nvController;
      const pre = window.__nvSsrPreHydrate;
      const rootAfter = document.querySelector('#app [data-nv-id="1"]');
      const searchAfter = document.querySelector('[data-testid="board-search-input"]');
      const statusAfter = document.querySelector('[data-testid="task-status-1"]');
      const invalidStyleAttrs = document.querySelectorAll('[font-weight],[text-align],[box-shadow]').length;
      return {
        isHydrated: ctrl.is_hydrated(),
        mismatches: Number(ctrl.hydration_mismatch_count()),
        adopted: Number(ctrl.hydration_adopted_count()),
        replaced: Number(ctrl.hydration_replaced_count()),
        seededRules: Number(ctrl.hydration_seeded_rules()),
        sheetRules: Number(ctrl.stylesheet_rule_count()),
        rootIdentityPreserved: pre.rootEl === rootAfter,
        searchIdentityPreserved: pre.elementsByTestId?.["board-search-input"] === searchAfter,
        statusIdentityPreserved: pre.elementsByTestId?.["task-status-1"] === statusAfter,
        invalidStyleAttrs,
        ssrHtmlBytes: pre.htmlBytes,
        ssrCssBytes: pre.cssBytes,
        legacyHtmlBytes: typeof ctrl.render_html === "function" ? ctrl.render_html().length : 0,
      };
    })()`
  );

  if (
    !hydrateStats.isHydrated ||
    hydrateStats.mismatches !== 0 ||
    hydrateStats.replaced !== 0 ||
    !(hydrateStats.adopted > 20) ||
    !(hydrateStats.seededRules > 0) ||
    !hydrateStats.rootIdentityPreserved ||
    !hydrateStats.searchIdentityPreserved ||
    !hydrateStats.statusIdentityPreserved ||
    hydrateStats.invalidStyleAttrs !== 0
  ) {
    throw new Error(`SSR hydration invariant failed: ${JSON.stringify(hydrateStats)}`);
  }

  // 7a. Verify preserved <input> focus & element identity across keyed SetChildren updates.
  await typeIntoInput(
    cdp,
    `document.querySelector('[data-testid="board-search-input"]')`,
    "AppKit",
    "hydrated board-search-input"
  );
  await waitForCondition(
    cdp,
    "Hydrated search filtered board to AET-102 while preserving <input> focus",
    () => {
      const text = document.getElementById("app")?.innerText || "";
      const inp = document.querySelector('[data-testid="board-search-input"]');
      return (
        text.includes("AET-102") &&
        !text.includes("AET-101") &&
        document.activeElement === inp &&
        inp === window.__nvSsrPreHydrate.elementsByTestId?.["board-search-input"]
      );
    }
  );
  await clickElement(
    cdp,
    `document.querySelector('[data-testid="board-search-clear"]')`,
    "hydrated board-search-clear"
  );
  await waitForCondition(
    cdp,
    "Hydrated board search cleared via root event delegation",
    () => (document.getElementById("app")?.innerText || "").includes("AET-101")
  );
  await clickElement(
    cdp,
    `document.querySelector('[data-testid="task-status-1"]')`,
    "hydrated task-status-1"
  );
  await waitForCondition(
    cdp,
    "Hydrated task-status-1 delegated click updated Done (2)",
    () => (document.getElementById("app")?.innerText || "").includes("Done (2)")
  );

  // The semantic-style probe is a dev-bundle export (`dev` feature).
  await cdp.send("Page.navigate", { url: `${baseUrl}/?app=studio&ws=off&bundle=dev` });
  await waitForCondition(
    cdp,
    "dev bundle (?bundle=dev) mounted StudioWorkspaceApp with the hydration probe export",
    () =>
      window.__nvBundle === "dev" &&
      typeof window.__nvWasmMod?.run_semantic_style_hydration_probe === "function" &&
      window.__nvController?.app_name === "StudioWorkspaceApp"
  );

  // 7c. Verify semantic HTML5 tags + non-empty rendered box-shadow / font-weight / text-align
  //     + zero-mismatch hydration identity preservation on the style probe.
  const styleProbe = await evalJs(
    cdp,
    `(() => {
      const host = document.createElement('div');
      host.id = 'nv-style-probe';
      document.body.appendChild(host);
      // First pass mounts SSR HTML + hydrates; capture pre-hydrate nodes from a second clean hydration pass.
      const firstMismatches = window.__nvWasmMod.run_semantic_style_hydration_probe('nv-style-probe');
      const cardBefore = host.querySelector('article[data-testid="probe-card"]');
      const headingBefore = host.querySelector('h1[data-testid="probe-heading"]');
      const linkBefore = host.querySelector('a[data-testid="probe-link"]');
      const secondMismatches = window.__nvWasmMod.run_semantic_style_hydration_probe('nv-style-probe');
      const cardAfter = host.querySelector('article[data-testid="probe-card"]');
      const headingAfter = host.querySelector('h1[data-testid="probe-heading"]');
      const linkAfter = host.querySelector('a[data-testid="probe-link"]');
      const cardStyle = cardAfter ? getComputedStyle(cardAfter) : null;
      const headingStyle = headingAfter ? getComputedStyle(headingAfter) : null;
      const res = {
        firstMismatches: Number(firstMismatches),
        secondMismatches: Number(secondMismatches),
        cardIdentity: Boolean(cardBefore && cardBefore === cardAfter),
        headingIdentity: Boolean(headingBefore && headingBefore === headingAfter),
        linkIdentity: Boolean(linkBefore && linkBefore === linkAfter),
        linkHref: linkAfter?.getAttribute('href'),
        boxShadow: cardStyle?.boxShadow || '',
        fontWeight: headingStyle?.fontWeight || '',
        textAlign: headingStyle?.textAlign || '',
        invalidAttrs: host.querySelectorAll('[box-shadow],[font-weight],[text-align]').length,
      };
      host.remove();
      return res;
    })()`
  );

  if (
    styleProbe.firstMismatches !== 0 ||
    styleProbe.secondMismatches !== 0 ||
    !styleProbe.cardIdentity ||
    !styleProbe.headingIdentity ||
    !styleProbe.linkIdentity ||
    styleProbe.linkHref !== "/docs/ssr" ||
    !styleProbe.boxShadow ||
    styleProbe.boxShadow === "none" ||
    styleProbe.fontWeight !== "700" ||
    styleProbe.textAlign !== "center" ||
    styleProbe.invalidAttrs !== 0
  ) {
    throw new Error(`Semantic SSR / RawStyleProps hydration probe failed: ${JSON.stringify(styleProbe)}`);
  }

  console.log(
    `    PASS SSR + Zero-Flicker Hydration (adopted=${hydrateStats.adopted}, mismatches=0, elBefore===elAfter, focus preserved, boxShadow=${styleProbe.boxShadow}, fontWeight=${styleProbe.fontWeight}, textAlign=${styleProbe.textAlign}, SSR=${hydrateStats.ssrHtmlBytes + hydrateStats.ssrCssBytes}B vs legacy=${hydrateStats.legacyHtmlBytes}B)`
  );

  // 7d. Hostile CommandBuffers against the live DOM path (root container, cycles, moves,
  //     reserved keys, CSS-only props, CSS injection, input type, draw ops, text vs children).
  const hostile = await evalJs(
    cdp,
    `(() => {
      const host = document.createElement('div');
      host.id = 'nv-hostile-probe';
      document.body.appendChild(host);
      window.__nvWasmMod.run_hostile_frame_probe('nv-hostile-probe');
      const all = (id) => host.querySelectorAll('[data-nv-id="' + id + '"]');
      const n = (id) => all(id)[0];
      const id = (el) => el?.getAttribute('data-nv-id');
      const root = host.firstElementChild;
      const res = {
        connected: host.isConnected && document.getElementById('nv-hostile-probe') === host,
        rootTag: root?.tagName,
        rootId: root?.getAttribute('data-nv-id'),
        rootChildren: root ? [...root.children].map(id).join(',') : '',
        counts: [2, 3, 4, 5, 6, 7, 8, 9, 10].map((i) => all(i).length).join(','),
        movedParent: id(n(6)?.parentElement),
        keptChildParent: id(n(7)?.parentElement),
        node6Tag: n(6)?.tagName,
        node6HasPara: n(6)?.classList.contains('nv-p') || false,
        node6Text: n(6)?.textContent,
        node6Elements: n(6)?.childElementCount,
        node7Text: n(7)?.textContent,
        node7Tag: n(7)?.tagName,
        node7HasInline: n(7)?.classList.contains('nv-i') || false,
        node9Tag: n(9)?.tagName,
        node9HasPara: n(9)?.classList.contains('nv-p') || false,
        node9Text: n(9)?.textContent,
        node9Elements: n(9)?.childElementCount,
        node10Tag: n(10)?.tagName,
        node10HasInline: n(10)?.classList.contains('nv-i') || false,
        node2Text: n(2)?.textContent,
        node2Elements: n(2)?.childElementCount,
        node2Class: n(2)?.getAttribute('class') || '',
        node2Style: n(2)?.getAttribute('style') || '',
        flexWrap: n(2) ? getComputedStyle(n(2)).flexWrap : '',
        fontWeight: n(2) ? getComputedStyle(n(2)).fontWeight : '',
        boxShadow: n(2) ? getComputedStyle(n(2)).boxShadow : '',
        hidden: [2, 3, 4, 6, 7, 8].filter((i) => n(i) && getComputedStyle(n(i)).display === 'none').join(','),
        inputType: n(3)?.getAttribute('type'),
        drawOps: n(4)?.getAttribute('data-nv-draw-ops'),
        rawAttrs: host.querySelectorAll('[flex-wrap],[font-weight],[box-shadow],[securetextentry],[role]').length,
      };
      host.remove();
      return res;
    })()`
  );
  const hostileExpected = {
    connected: true,
    rootTag: "NAV",
    rootId: "1",
    rootChildren: "2,3,4,8,9",
    counts: "1,1,1,0,1,1,1,1,1",
    movedParent: "8",
    keptChildParent: "6",
    node6Tag: "SPAN",
    node6HasPara: true,
    node6Text: "replaced own textkept child",
    node6Elements: 1,
    node7Text: "kept child",
    node7Tag: "SPAN",
    node7HasInline: true,
    node9Tag: "DIV",
    node9HasPara: false,
    node9Text: "after detach",
    node9Elements: 1,
    node10Tag: "SPAN",
    node10HasInline: false,
    node2Text: "restored text",
    node2Elements: 0,
    flexWrap: "wrap",
    fontWeight: "700",
    boxShadow: "none",
    hidden: "",
    inputType: null,
    drawOps: null,
    rawAttrs: 0,
  };
  const hostileDiff = Object.entries(hostileExpected).filter(([k, v]) => hostile[k] !== v);
  if (hostileDiff.length || hostile.node2Class.includes("evil") || hostile.node2Style.includes("255, 0, 0")) {
    throw new Error(`Hostile frame probe failed (${JSON.stringify(hostileDiff)}): ${JSON.stringify(hostile)}`);
  }
  console.log("    PASS hostile CommandBuffers on the live DOM (root kept, moves/cycles/repeats, reserved keys, CSS-only props)");

  // 7d2. Track 2A live Chrome DOM behavioral probe:
  //      - P0#1 + P1#6: post-flush requested_scroll_seq on Frame 1 mount & 1 -> 0 -> 1 reset
  //      - P0#2: Overlay-only open/close driving real <dialog>:modal and [popover]:popover-open
  //      - P0#3 + P1#7-web: OverlayAnchorFallbackManager inline style cleanup + anchor-name strip
  //      - P0#5: disabled capture exclusion + live CDP pointer capture pruned on mid-drag removal
  const t2aSetup = await evalJs(
    cdp,
    `(() => {
      const host = document.createElement('div');
      host.id = 'nv-track2a-probe';
      host.style.cssText = 'position:fixed;inset:0;z-index:99999;background:#fff;';
      document.body.appendChild(host);
      const probe = new window.__nvWasmMod.Track2aProbe('nv-track2a-probe');
      window.__nvTrack2aProbe = probe;
      window.__nvTrack2aHost = host;
      const by = (tid) => host.querySelector('[data-testid="' + tid + '"]');
      const sc = by('t2a-scroller');
      const dlg = by('t2a-dialog');
      const pop = by('t2a-popover');
      const anc = by('t2a-anchor');
      const ov = by('t2a-anchored-ov');
      const dcap = by('t2a-disabled-cap');
      const lcap = by('t2a-live-cap');
      const supportsAnchor = CSS.supports('anchor-name', '--a') && CSS.supports('position-area', 'bottom center');
      const f1 = {
        scrollTop1: sc?.scrollTop ?? -1,
        dlgModal1: dlg?.matches(':modal') ?? null,
        popOpen1: pop?.matches(':popover-open') ?? null,
        ovLeft1: ov?.style.getPropertyValue('left') || '',
        ovTop1: ov?.style.getPropertyValue('top') || '',
        ovPosArea1: ov?.style.getPropertyValue('position-area') || '',
        anchorName1: supportsAnchor ? getComputedStyle(anc).getPropertyValue('anchor-name') : '--nv-a-t2a-anchor',
        disabledCapAttr: dcap?.getAttribute('data-nv-capture'),
      };
      probe.step_open_overlays_and_reset_scroll_zero();
      const f2 = {
        dlgModal2: dlg?.matches(':modal') ?? null,
        popOpen2: pop?.matches(':popover-open') ?? null,
      };
      if (sc) sc.scrollTop = 0;
      const scrollTopReset = sc?.scrollTop ?? -1;
      probe.step_scroll_seq_one_and_close_overlays();
      const leakedProps = ['position', 'position-area', 'margin', 'left', 'top', 'max-width', 'max-height']
        .filter((p) => (ov?.style.getPropertyValue(p) || '') !== '');
      const f3 = {
        scrollTopReset,
        scrollTop3: sc?.scrollTop ?? -1,
        dlgOpen3: dlg?.open ?? null,
        dlgModal3: dlg?.matches(':modal') ?? null,
        popOpen3: pop?.matches(':popover-open') ?? null,
        leakedProps,
        anchorName3: supportsAnchor ? getComputedStyle(anc).getPropertyValue('anchor-name') : 'none',
      };
      const dRect = dcap.getBoundingClientRect();
      const lRect = lcap.getBoundingClientRect();
      probe.drain_events_summary();
      return {
        f1,
        f2,
        f3,
        dCenter: { x: dRect.left + dRect.width / 2, y: dRect.top + dRect.height / 2 },
        lCenter: { x: lRect.left + lRect.width / 2, y: lRect.top + lRect.height / 2 },
      };
    })()`
  );

  // Real Chromium pointer input on disabled capture target: must NOT capture!
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mousePressed",
    x: t2aSetup.dCenter.x,
    y: t2aSetup.dCenter.y,
    button: "left",
    buttons: 1,
    clickCount: 1,
  });
  const dDownEv = await evalJs(cdp, `window.__nvTrack2aProbe.drain_events_summary()`);
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mouseMoved",
    x: 340,
    y: 340,
    buttons: 1,
  });
  const dMoveEv = await evalJs(cdp, `window.__nvTrack2aProbe.drain_events_summary()`);
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mouseReleased",
    x: 340,
    y: 340,
    button: "left",
    buttons: 0,
    clickCount: 1,
  });
  await evalJs(cdp, `window.__nvTrack2aProbe.drain_events_summary()`);

  // Real Chromium pointer input on enabled capture target + mid-drag DOM removal!
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mousePressed",
    x: t2aSetup.lCenter.x,
    y: t2aSetup.lCenter.y,
    button: "left",
    buttons: 1,
    clickCount: 1,
  });
  const lDownEv = await evalJs(cdp, `window.__nvTrack2aProbe.drain_events_summary()`);
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mouseMoved",
    x: 360,
    y: 360,
    buttons: 1,
  });
  const lMoveEv = await evalJs(cdp, `window.__nvTrack2aProbe.drain_events_summary()`);
  await evalJs(cdp, `window.__nvTrack2aProbe.step_remove_live_cap()`);
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mouseMoved",
    x: 380,
    y: 380,
    buttons: 1,
  });
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mouseReleased",
    x: 380,
    y: 380,
    button: "left",
    buttons: 0,
    clickCount: 1,
  });
  const lAfterRemoveEv = await evalJs(
    cdp,
    `(() => {
      const summary = window.__nvTrack2aProbe.drain_events_summary();
      window.__nvTrack2aProbe.free();
      delete window.__nvTrack2aProbe;
      window.__nvTrack2aHost.remove();
      delete window.__nvTrack2aHost;
      return summary;
    })()`
  );

  if (
    t2aSetup.f1.scrollTop1 < 100 ||
    t2aSetup.f1.dlgModal1 !== false ||
    t2aSetup.f1.popOpen1 !== false ||
    !t2aSetup.f1.ovLeft1 ||
    !t2aSetup.f1.ovTop1 ||
    t2aSetup.f1.ovPosArea1 !== "none" ||
    !t2aSetup.f1.anchorName1.includes("--nv-a-t2a-anchor") ||
    t2aSetup.f1.disabledCapAttr !== null ||
    t2aSetup.f2.dlgModal2 !== true ||
    t2aSetup.f2.popOpen2 !== true ||
    t2aSetup.f3.scrollTopReset !== 0 ||
    t2aSetup.f3.scrollTop3 < 100 ||
    t2aSetup.f3.dlgOpen3 !== false ||
    t2aSetup.f3.dlgModal3 !== false ||
    t2aSetup.f3.popOpen3 !== false ||
    t2aSetup.f3.leakedProps.length !== 0 ||
    t2aSetup.f3.anchorName3.includes("--nv-a-t2a-anchor") ||
    dDownEv.includes("cap=1") ||
    dMoveEv.includes("8:") ||
    !lDownEv.includes("9:down:cap=1;") ||
    !lMoveEv.includes("9:move:cap=1;") ||
    lAfterRemoveEv.includes("9:")
  ) {
    throw new Error(
      `Track 2A live DOM probe failed: ${JSON.stringify({
        t2aSetup,
        dDownEv,
        dMoveEv,
        lDownEv,
        lMoveEv,
        lAfterRemoveEv,
      })}`
    );
  }
  console.log(
    `    PASS Track 2A live Chrome DOM probe (post-flush scrollTop=${t2aSetup.f1.scrollTop1}->0->${t2aSetup.f3.scrollTop3}, Overlay :modal & :popover-open, fallback inline strip, anchor-name strip, disabled/mid-drag capture hardened)`
  );
}
