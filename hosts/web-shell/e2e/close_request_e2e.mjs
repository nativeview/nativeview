/**
 * Live Chrome CDP suite for close requests on the Kitchen Sink Overlays section
 * ([INV:close-request-single-path]). The HTML popover mode derives from the overlay flags
 * (`OverlaySpec::html_popover_mode`), so the browser's close watcher stack matches the runtime:
 *
 * 1. Escapable `Popover` (`ks-popover`) is `popover="auto"`: a real `Escape` closes it, and the
 *    app saw the close (the next trigger press opens it again).
 * 2. Non-escapable `Popover` (`ks-sticky-popover`, `close_on_escape: false`) is
 *    `popover="manual"`: a real `Escape` keeps it open.
 * 3. Its outside press still light-dismisses it (Web overlay runtime, `data-nve-light-dismiss`),
 *    and a press on its own trigger closes it exactly once (no dismiss-then-reopen).
 * 4. A backdrop-but-not-Escape `Dialog` (`ks-sticky-dialog`) renders `closedby="none"` derived from
 *    its flags (`OverlaySpec::html_closed_by`): a real `Escape` keeps it open, a real backdrop
 *    press closes it through the emulated light dismiss (as on every native host), and the app
 *    state followed (its trigger reopens it).
 */

const ESCAPE = { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 };

export async function runCloseRequestSuite({ cdp, evalJs, waitForCondition, clickElement, pressKey }) {
  const q = (tid) => `document.querySelector('#app [data-testid="${tid}"]')`;
  const isOpen = (tid) => `Boolean(${q(tid)}?.matches(':popover-open'))`;
  const settle = () => new Promise((r) => setTimeout(r, 250));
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
    `${q("ks-sticky-popover-content")}?.getAttribute('data-nve-light-dismiss')`
  );
  if (lightDismissAnchor !== "ks-sticky-popover-trigger") {
    throw new Error(`sticky popover data-nve-light-dismiss="${lightDismissAnchor}"`);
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
  const attrs = await evalJs(cdp, `[${dlg}.getAttribute('closedby'), ${dlg}.hasAttribute('data-nve-light-dismiss')]`);
  if (attrs[0] !== "none" || attrs[1] !== true) {
    throw new Error(`sticky dialog closedby="${attrs[0]}", data-nve-light-dismiss=${attrs[1]}`);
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
}
