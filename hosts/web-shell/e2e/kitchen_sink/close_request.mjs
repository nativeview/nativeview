/**
 * Live Chrome CDP suite for close requests on the Kitchen Sink Overlays section
 * ([INV:close-request-single-path]). The HTML popover mode derives from the overlay flags
 * (`OverlaySpec::html_popover_mode`), so the browser's close watcher stack matches the runtime:
 *
 * 1. Escapable `Popover` (`ks-popover`) is `popover="auto"`: a real `Escape` closes it, and the
 *    app saw the close (the next trigger press opens it again).
 * 2. Non-escapable `Popover` (`ks-sticky-popover`, `close_on_escape: false`) is
 *    `popover="manual"`: a real `Escape` keeps it open.
 * 3. Its outside press still light-dismisses it (Web overlay runtime, `data-nv-light-dismiss`),
 *    and a press on its own trigger closes it exactly once (no dismiss-then-reopen).
 * 4. A backdrop-but-not-Escape `Dialog` (`ks-sticky-dialog`) renders `closedby="none"` derived from
 *    its flags (`OverlaySpec::html_closed_by`): a real `Escape` keeps it open, a real backdrop
 *    press closes it through the emulated light dismiss (as on every native host), and the app
 *    state followed (its trigger reopens it).
 * 5. Headless `nativeview-primitives` dialogs (`ks-headless*`, plain elements the browser has no
 *    close watcher for) close on `Escape` topmost first, through a `CloseWatcher` per dialog (no
 *    extra `keydown` listener): nested headless dialogs, a native `popover="auto"` opened above
 *    one, and a non-escapable one that swallows the request.
 * 6. `popover="hint"`: a hovered tooltip opens without closing an open `popover="auto"`, and
 *    `Escape` closes the hint first, then the popover.
 * 7. A hovered `HoverCard` is a hint too: it opens over an open `popover="auto"` without closing it,
 *    stays open while the real pointer crosses the gap to it diagonally, and a press outside
 *    closes it (light dismiss).
 * 8. `HitAreaCard`: two 16×16 buttons (`ks-hit-plain` vs `ks-hit-outset` with `hit-outset-3`) keep
 *    identical layout size while a click 8px outside `ks-hit-outset` registers, 16px outside misses,
 *    and a `hit-outset-2` `HoverCard` trigger opens from its outset ring and stays open across the
 *    gap so the button inside the card can be pressed.
 *
 * `runCloseRequestFallbackSuite` reloads with `window.CloseWatcher` deleted and
 * `popover-hint` missing from the published caps: the same headless sequence runs through the
 * `keydown` close-request listener, which exists only while a headless dialog is open, and the
 * tooltip is written `popover="manual"`.
 */

const ESCAPE = { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 };
const q = (tid) => `document.querySelector('#app [data-testid="${tid}"]')`;
const settle = () => new Promise((r) => setTimeout(r, 250));

/** `keydown` listeners on `window` (the document key dispatcher, plus ours while needed). */
async function windowKeydownListeners(cdp) {
  const { result } = await cdp.send("Runtime.evaluate", { expression: "window" });
  const { listeners } = await cdp.send("DOMDebugger.getEventListeners", { objectId: result.objectId });
  await cdp.send("Runtime.releaseObject", { objectId: result.objectId });
  return listeners.filter((l) => l.type === "keydown").length;
}

/**
 * Phase 5: headless dialogs. `viaWatcher` asserts the route: `CloseWatcher` (no listener added)
 * or the `keydown` fallback (one listener, only while a headless dialog is open).
 */
async function runHeadlessPhase({ cdp, evalJs, waitForCondition, clickElement, pressKey }, viaWatcher) {
  const escape = async () => {
    await pressKey(cdp, ESCAPE);
    await settle();
  };
  const present = (tid) => evalJs(cdp, `Boolean(${q(tid)})`);
  const state = async () => ({
    headless: await present("ks-headless"),
    nested: await present("ks-headless-nested"),
    sticky: await present("ks-headless-sticky"),
    popover: await evalJs(cdp, `Boolean(${q("ks-headless-popover-content")}?.matches(':popover-open'))`),
  });
  const expect = async (label, want) => {
    const got = await state();
    for (const [k, v] of Object.entries(want)) {
      if (got[k] !== v) throw new Error(`${label}: ${JSON.stringify(got)}, expected ${JSON.stringify(want)}`);
    }
  };
  const open = async (tid, content) => {
    await clickElement(cdp, q(tid), `open ${content}`);
    await waitForCondition(cdp, `${content} open`, `() => Boolean(${q(content)})`);
  };

  await waitForCondition(cdp, "headless card mounted", `() => Boolean(${q("ks-headless-trigger")})`);
  const baseline = await windowKeydownListeners(cdp);
  await open("ks-headless-trigger", "ks-headless");
  // Plain overlays use a manual popover for top-layer paint. Only the runtime owns Escape.
  const promoted = await evalJs(cdp, `${q("ks-headless")}.matches(
    'div[role="dialog"][aria-modal="true"][popover="manual"][data-nv-plain-popover="modal"]:popover-open'
  )`);
  if (!promoted) throw new Error("Expected the plain dialog DIV in the manual popover layer");
  const listening = await windowKeydownListeners(cdp);
  if (listening !== baseline + (viaWatcher ? 0 : 1)) {
    throw new Error(`window keydown listeners ${baseline} -> ${listening} with a headless dialog open (viaWatcher=${viaWatcher})`);
  }
  await escape();
  await expect("Escape closes the headless dialog", { headless: false });
  if ((await windowKeydownListeners(cdp)) !== baseline) throw new Error("keydown listener outlived the headless dialog");

  // Nested: topmost first.
  await open("ks-headless-trigger", "ks-headless");
  await open("ks-headless-nested-trigger", "ks-headless-nested");
  await escape();
  await expect("Escape closes the nested dialog only", { headless: true, nested: false });
  await escape();
  await expect("second Escape closes the outer dialog", { headless: false });

  // A native popover="auto" opened above a headless dialog closes first.
  await open("ks-headless-trigger", "ks-headless");
  await clickElement(cdp, q("ks-headless-popover-trigger"), "open native popover");
  await waitForCondition(cdp, "native popover open", `() => ${q("ks-headless-popover-content")}?.matches(':popover-open')`);
  await escape();
  await expect("Escape closes the native popover above", { headless: true, popover: false });
  await escape();
  await expect("then the headless dialog", { headless: false });

  // A non-escapable headless dialog swallows the request; the one beneath stays open.
  await open("ks-headless-trigger", "ks-headless");
  await open("ks-headless-sticky-trigger", "ks-headless-sticky");
  await escape();
  await escape();
  await expect("non-escapable dialog swallows Escape", { headless: true, sticky: true });
  await clickElement(cdp, q("ks-headless-sticky-close"), "close non-escapable dialog");
  await waitForCondition(cdp, "non-escapable dialog closed", `() => !${q("ks-headless-sticky")}`);
  await escape();
  await expect("the dialog beneath closes once the blocker is gone", { headless: false });

  // The app consumed the key (a focused text field's own Escape is not involved): an Escape
  // preventDefault()ed by the page is no close request.
  await open("ks-headless-trigger", "ks-headless");
  await evalJs(cdp, `window.addEventListener('keydown', (e) => e.key === 'Escape' && e.preventDefault(), { capture: true, once: true }); 1`);
  await escape();
  await expect("a preventDefault()ed Escape is no close request", { headless: true });
  await escape();
  await expect("the next Escape closes it", { headless: false });
  console.log(`    PASS headless dialogs close topmost first via ${viaWatcher ? "CloseWatcher" : "the keydown fallback"}`);
}

/** Phase 6: a hint tooltip opens over an open popover="auto" without closing it. */
async function runHintPhase({ cdp, evalJs, waitForCondition, clickElement, pressKey }, hintSupported) {
  const tipOpen = `Boolean(${q("ks-tooltip-bubble")}?.matches(':popover-open'))`;
  const popOpen = `Boolean(${q("ks-popover-content")}?.matches(':popover-open'))`;
  await clickElement(cdp, q("ks-popover-trigger"), "open ks-popover");
  await waitForCondition(cdp, "ks-popover open", `() => ${popOpen}`);
  const r = await evalJs(cdp, `(() => { const b = ${q("ks-tooltip-trigger")}.getBoundingClientRect(); return { x: b.x + b.width / 2, y: b.y + b.height / 2 }; })()`);
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: r.x, y: r.y, button: "none" });
  await waitForCondition(cdp, "tooltip open on hover", `() => ${tipOpen}`);
  const mode = await evalJs(cdp, `${q("ks-tooltip-bubble")}.getAttribute('popover')`);
  const want = hintSupported ? "hint" : "manual";
  if (mode !== want) throw new Error(`tooltip popover="${mode}", expected "${want}"`);
  await settle();
  if (!(await evalJs(cdp, popOpen))) throw new Error(`opening the ${mode} tooltip closed popover="auto"`);
  await pressKey(cdp, ESCAPE);
  await waitForCondition(cdp, "Escape closes the tooltip", `() => !${tipOpen}`);
  await settle();
  if (!(await evalJs(cdp, popOpen))) throw new Error("Escape closed the popover together with the tooltip");
  await pressKey(cdp, ESCAPE);
  await waitForCondition(cdp, "second Escape closes the popover", `() => !${popOpen}`);
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 5, y: 5, button: "none" });
  console.log(`    PASS ${mode} tooltip coexists with popover="auto"; Escape closes the tooltip first`);
}

/** Phase 7: a hover card is a reachable hint that leaves an open popover="auto" open. */
async function runHoverCardPhase({ cdp, evalJs, waitForCondition, clickElement, pressKey, capturePng, qaDir }, hintSupported) {
  const cardOpen = `Boolean(${q("ks-hover-card-content")}?.matches(':popover-open'))`;
  const popOpen = `Boolean(${q("ks-popover-content")}?.matches(':popover-open'))`;
  const rect = (tid) => evalJs(cdp, `(() => { const b = ${q(tid)}.getBoundingClientRect(); return { x: b.x, y: b.y, w: b.width, h: b.height }; })()`);
  const move = (x, y) => cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y, button: "none" });
  await clickElement(cdp, q("ks-popover-trigger"), "open ks-popover");
  await waitForCondition(cdp, "ks-popover open", `() => ${popOpen}`);
  const t = await rect("ks-hover-card-trigger");
  await move(t.x + t.w / 2, t.y + t.h / 2);
  await waitForCondition(cdp, "hover card open on hover", `() => ${cardOpen}`);
  const mode = await evalJs(cdp, `${q("ks-hover-card-content")}.getAttribute('popover')`);
  const want = hintSupported ? "hint" : "manual";
  if (mode !== want) throw new Error(`hover card popover="${mode}", expected "${want}"`);
  await settle();
  if (!(await evalJs(cdp, popOpen))) throw new Error(`opening the ${mode} hover card closed popover="auto"`);
  // Leave the trigger's bottom edge and cross the gap toward the card's far corner in small
  // steps, as a hand would (16 ms apart), then land inside the card.
  const c = await rect("ks-hover-card-content");
  const from = { x: t.x + t.w * 0.8, y: t.y + t.h - 1 };
  const to = { x: c.x + c.w * 0.15, y: c.y + Math.min(24, c.h / 2) };
  for (let i = 0; i <= 12; i++) {
    await move(from.x + ((to.x - from.x) * i) / 12, from.y + ((to.y - from.y) * i) / 12);
    await new Promise((r) => setTimeout(r, 16));
  }
  await new Promise((r) => setTimeout(r, 400));
  if (!(await evalJs(cdp, cardOpen))) throw new Error("hover card closed while the pointer crossed the gap to it");
  if (!(await evalJs(cdp, popOpen))) throw new Error("crossing to the hover card closed popover=\"auto\"");
  await capturePng?.(cdp, qaDir, `web-hover-card-crossed-${hintSupported ? "hint" : "manual"}`);
  // Escape closes the hint first (the card holds no focus; the trigger handles Escape too).
  await pressKey(cdp, ESCAPE);
  await waitForCondition(cdp, "Escape closes the hover card", `() => !${cardOpen}`);
  await pressKey(cdp, ESCAPE);
  await waitForCondition(cdp, "second Escape closes the popover", `() => !${popOpen}`);
  await move(5, 5);
  console.log(`    PASS ${mode} hover card coexists with popover="auto" and stays open across the gap`);
}

/** Phase 8: `hit_outset` expands pointer/hover hit area via `::before` without shifting layout. */
async function runHitAreaPhase({ cdp, evalJs, waitForCondition, clickElement, pressKey, capturePng, qaDir }) {
  const clickPt = async (x, y) => {
    await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y, button: "none" });
    await cdp.send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", clickCount: 1 });
    await cdp.send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", clickCount: 1 });
  };
  const rect = (tid) =>
    evalJs(cdp, `(() => { const b = ${q(tid)}.getBoundingClientRect(); return { x: b.x, y: b.y, w: b.width, h: b.height }; })()`);
  const text = (tid) => evalJs(cdp, `${q(tid)}?.textContent ?? ""`);

  await waitForCondition(cdp, "hit area card mounted", `() => Boolean(${q("ks-hit-area-card")})`);
  await evalJs(cdp, `${q("ks-hit-area-card")}.scrollIntoView({ block: 'center' }); 1`);
  await settle();

  const plainR = await rect("ks-hit-plain");
  const outsetR = await rect("ks-hit-outset");
  if (Math.abs(plainR.w - outsetR.w) > 1 || Math.abs(plainR.h - outsetR.h) > 1) {
    throw new Error(`hit-outset altered layout box: plain=${JSON.stringify(plainR)} outset=${JSON.stringify(outsetR)}`);
  }
  const hasHo = await evalJs(
    cdp,
    `[${q("ks-hit-plain")}.classList.contains('nv-ho'), ${q("ks-hit-outset")}.classList.contains('nv-ho')]`
  );
  if (hasHo[0] !== false || hasHo[1] !== true) {
    throw new Error(`expected .nv-ho only on ks-hit-outset, got ${JSON.stringify(hasHo)}`);
  }

  // 8px outside plain button misses; center hits.
  await clickPt(plainR.x - 8, plainR.y + plainR.h / 2);
  await settle();
  if ((await text("ks-hit-plain-count")) !== "Presses: 0") {
    throw new Error(`8px outside plain button counted: ${await text("ks-hit-plain-count")}`);
  }
  await clickPt(plainR.x + plainR.w / 2, plainR.y + plainR.h / 2);
  await waitForCondition(cdp, "plain button center click counted", `() => ${q("ks-hit-plain-count")}?.textContent === 'Presses: 1'`);

  // 8px outside hit-outset-3 (12px ring) hits; 16px outside misses.
  await clickPt(outsetR.x - 8, outsetR.y + outsetR.h / 2);
  await waitForCondition(cdp, "8px outside hit-outset-3 counted", `() => ${q("ks-hit-outset-count")}?.textContent === 'Presses: 1'`);
  await clickPt(outsetR.x - 16, outsetR.y + outsetR.h / 2);
  await settle();
  if ((await text("ks-hit-outset-count")) !== "Presses: 1") {
    throw new Error(`16px outside hit-outset-3 should miss, got ${await text("ks-hit-outset-count")}`);
  }

  // Toggle visual ring ON and capture for visual inspection.
  await clickElement(cdp, q("ks-hit-rings"), "show grown hit area ring");
  await waitForCondition(cdp, "hit ring overlay visible", `() => Boolean(${q("ks-hit-ring")})`);
  await capturePng?.(cdp, qaDir, "web-hit-area-rings");

  // Hover 5px outside the hit-outset-2 (8px) HoverCard trigger, cross the gap, press action inside.
  const triggerR = await evalJs(
    cdp,
    `(() => { const b = ${q("ks-hit-hover-card-trigger")}.getBoundingClientRect(); return { x: b.x, y: b.y, w: b.width, h: b.height }; })()`
  );
  const move = (x, y) => cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y, button: "none" });
  await move(triggerR.x - 5, triggerR.y + triggerR.h / 2);
  await waitForCondition(
    cdp,
    "hit-outset-2 hover card opened from outset ring",
    `() => Boolean(${q("ks-hit-hover-card-content")}?.matches(':popover-open'))`
  );
  const cardR = await rect("ks-hit-hover-card-content");
  const from = { x: triggerR.x + triggerR.w / 2, y: triggerR.y + triggerR.h / 2 };
  const to = { x: cardR.x + cardR.w / 2, y: cardR.y + Math.min(24, cardR.h / 2) };
  for (let i = 0; i <= 10; i++) {
    await move(from.x + ((to.x - from.x) * i) / 10, from.y + ((to.y - from.y) * i) / 10);
    await new Promise((r) => setTimeout(r, 16));
  }
  await clickElement(cdp, q("ks-hit-card-action"), "press action inside hover card");
  await waitForCondition(cdp, "hover card action counted", `() => ${q("ks-hit-card-count")}?.textContent === 'Card presses: 1'`);
  await capturePng?.(cdp, qaDir, "web-hit-area-hover-card");
  await pressKey(cdp, ESCAPE);
  await waitForCondition(
    cdp,
    "Escape closes hit-area hover card",
    `() => !${q("ks-hit-hover-card-content")}?.matches(':popover-open')`
  );
  await move(5, 5);
  console.log("    PASS HitAreaCard hit-outset-3 clicks, 16px miss, visual ring, and hit-outset-2 HoverCard reachability");
}

/**
 * Reloads Kitchen Sink without `CloseWatcher` and without `popover-hint` in the published caps
 * (the first module to probe adopts `document.__nvHost.caps`), then reruns phases 5 and 6.
 */
export async function runCloseRequestFallbackSuite(ctx) {
  const { cdp, evalJs, waitForCondition, clickElement, baseUrl, url } = ctx;
  const caps = await evalJs(cdp, "JSON.stringify(document.__nvHost?.caps ?? [])");
  const seeded = JSON.parse(caps).filter((c) => c !== "popover-hint" && c !== "close-watcher");
  const { identifier } = await cdp.send("Page.addScriptToEvaluateOnNewDocument", {
    source: `delete window.CloseWatcher; document.__nvHost = { caps: ${JSON.stringify(seeded)} };`,
  });
  try {
    await cdp.send("Page.navigate", { url: `${baseUrl}/${url}` });
    await waitForCondition(cdp, "Kitchen Sink remounted", () => window.__nvController?.app_name === "KitchenSinkApp");
    const live = await evalJs(cdp, "JSON.stringify([typeof CloseWatcher, document.__nvHost.caps.includes('popover-hint')])");
    if (live !== '["undefined",false]') throw new Error(`fallback setup failed: ${live}`);
    await clickElement(cdp, q("ks-nav-overlays"), "Navigate to Overlays");
    await runHeadlessPhase(ctx, false);
    await runHintPhase(ctx, false);
    await runHoverCardPhase(ctx, false);
  } finally {
    await cdp.send("Page.removeScriptToEvaluateOnNewDocument", { identifier });
  }
}

export async function runCloseRequestSuite(ctx) {
  const { cdp, evalJs, waitForCondition, clickElement, pressKey } = ctx;
  const isOpen = (tid) => `Boolean(${q(tid)}?.matches(':popover-open'))`;
  const escape = () => pressKey(cdp, ESCAPE);
  const open = async (base) => {
    await clickElement(cdp, q(`${base}-trigger`), `open ${base}`);
    await waitForCondition(cdp, `${base} open`, `() => ${isOpen(`${base}-content`)}`);
  };
  const expectMode = async (base, mode) => {
    const actual = await evalJs(cdp, `${q(`${base}-content`)}?.getAttribute('popover')`);
    if (actual !== mode) throw new Error(`${base} popover="${actual}", expected "${mode}"`);
  };

  await waitForCondition(cdp, "sticky popover mounted", `() => Boolean(${q("ks-sticky-popover-trigger")})`);

  // 1. Escapable popover closes on Escape, and the app state followed the native close.
  await open("ks-popover");
  await expectMode("ks-popover", "auto");
  await escape();
  await waitForCondition(cdp, "Escape closes ks-popover", `() => !${isOpen("ks-popover-content")}`);
  await settle();
  await open("ks-popover");
  await escape();
  await waitForCondition(cdp, "Escape closes reopened ks-popover", `() => !${isOpen("ks-popover-content")}`);
  console.log("    PASS escapable Popover (popover=auto) closes on Escape");

  // 2. Non-escapable popover ignores Escape (focus on its trigger and inside it).
  await open("ks-sticky-popover");
  await expectMode("ks-sticky-popover", "manual");
  const lightDismissAnchor = await evalJs(
    cdp,
    `${q("ks-sticky-popover-content")}?.getAttribute('data-nv-light-dismiss')`
  );
  if (lightDismissAnchor !== "ks-sticky-popover-trigger") {
    throw new Error(`sticky popover data-nv-light-dismiss="${lightDismissAnchor}"`);
  }
  await escape();
  await settle();
  if (!(await evalJs(cdp, isOpen("ks-sticky-popover-content")))) {
    throw new Error("Escape closed the non-escapable popover");
  }
  await evalJs(cdp, `${q("ks-sticky-popover-content")}.focus()`);
  await escape();
  await settle();
  if (!(await evalJs(cdp, isOpen("ks-sticky-popover-content")))) {
    throw new Error("Escape inside the non-escapable popover closed it");
  }
  console.log("    PASS non-escapable Popover (popover=manual) stays open on Escape");

  // 3a. A press on its trigger closes it once (anchor excluded from light dismiss).
  await clickElement(cdp, q("ks-sticky-popover-trigger"), "toggle sticky popover closed");
  await waitForCondition(cdp, "trigger press closes sticky popover", `() => !${isOpen("ks-sticky-popover-content")}`);
  await settle();
  if (await evalJs(cdp, isOpen("ks-sticky-popover-content"))) {
    throw new Error("trigger press light-dismissed and reopened the sticky popover");
  }

  // 3b. An outside press on inert content light-dismisses it; the app state follows.
  await open("ks-sticky-popover");
  const point = await evalJs(
    cdp,
    `(() => {
      const pop = ${q("ks-sticky-popover-content")};
      const trigger = ${q("ks-sticky-popover-trigger")};
      const interactive = 'button, a, input, select, textarea, [role="button"], [tabindex], [popover]';
      for (let y = 40; y < innerHeight - 20; y += 24) {
        for (let x = 20; x < innerWidth - 20; x += 24) {
          const el = document.elementFromPoint(x, y);
          if (!el || !document.getElementById('app').contains(el)) continue;
          if (pop.contains(el) || trigger.contains(el) || el.closest(interactive)) continue;
          return { x, y };
        }
      }
      return null;
    })()`
  );
  if (!point) throw new Error("no inert point outside the sticky popover");
  for (const type of ["mousePressed", "mouseReleased"]) {
    await cdp.send("Input.dispatchMouseEvent", { type, x: point.x, y: point.y, button: "left", clickCount: 1 });
  }
  await waitForCondition(cdp, "outside press light-dismisses sticky popover", `() => !${isOpen("ks-sticky-popover-content")}`);
  await open("ks-sticky-popover");
  await clickElement(cdp, q("ks-sticky-popover-trigger"), "close sticky popover");
  await waitForCondition(cdp, "sticky popover closed", `() => !${isOpen("ks-sticky-popover-content")}`);
  console.log("    PASS non-escapable Popover light-dismisses on an outside press, toggles once on its trigger");

  // 4. Backdrop-but-not-Escape Dialog.
  const dlg = q("ks-sticky-dialog");
  const dlgOpen = `Boolean(${dlg}?.open)`;
  const openDialog = async () => {
    await clickElement(cdp, q("ks-sticky-dialog-trigger"), "open sticky dialog");
    await waitForCondition(cdp, "sticky dialog open", `() => ${dlgOpen} && ${dlg}.matches(':modal')`);
  };
  await openDialog();
  const attrs = await evalJs(cdp, `[${dlg}.getAttribute('closedby'), ${dlg}.hasAttribute('data-nv-light-dismiss')]`);
  if (attrs[0] !== "none" || attrs[1] !== true) {
    throw new Error(`sticky dialog closedby="${attrs[0]}", data-nv-light-dismiss=${attrs[1]}`);
  }
  await escape();
  await settle();
  if (!(await evalJs(cdp, dlgOpen))) throw new Error("Escape closed the non-escapable dialog");
  const corner = await evalJs(cdp, `(() => { const r = ${dlg}.getBoundingClientRect(); return { x: Math.max(2, r.left / 2), y: Math.max(2, r.top / 2) }; })()`);
  for (const type of ["mousePressed", "mouseReleased"]) {
    await cdp.send("Input.dispatchMouseEvent", { type, x: corner.x, y: corner.y, button: "left", clickCount: 1 });
  }
  await waitForCondition(cdp, "backdrop press closes sticky dialog", `() => !${dlgOpen}`);
  await settle();
  await openDialog();  // the app saw the close: its trigger opens it again
  await clickElement(cdp, q("ks-sticky-dialog-close"), "close sticky dialog");
  await waitForCondition(cdp, "sticky dialog closed", `() => !${dlgOpen}`);
  console.log("    PASS backdrop-only Dialog (closedby=none + emulated light dismiss) ignores Escape, closes on the backdrop");

  const caps = await evalJs(cdp, "JSON.stringify(document.__nvHost.caps)");
  if (!caps.includes("close-watcher")) throw new Error(`this Chrome lacks CloseWatcher: ${caps}`);
  await runHeadlessPhase(ctx, true);
  await runHintPhase(ctx, caps.includes("popover-hint"));
  await runHoverCardPhase(ctx, caps.includes("popover-hint"));
  await runHitAreaPhase(ctx);
}
