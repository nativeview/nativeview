import { capturePng, findByTestId } from "./helpers.mjs";

/**
 * Display Cutout live readout + simulated cutout switcher + spring-morphing Island Toasts
 * (Dynamic Island, Notch, Punch-Hole, Action button, Rapid Retargeting, Glass, Reduced Motion,
 * and WAI-ARIA `role="status"`/`aria-live="polite"` vs `role="alert"`/`"assertive"`).
 */
export async function runIslandToastsShowcase({
  cdp,
  evalJs,
  waitForCondition,
  clickElement,
  qaDir,
}) {
  const osReadout = await evalJs(
    cdp,
    `(() => {
      const card = document.querySelector('[data-testid="ks-island-toasts-card"]');
      if (card) card.scrollIntoView({ block: 'center' });
      return document.querySelector('[data-testid="ks-cutout-os-readout"]')?.textContent || '';
    })()`
  );
  if (!osReadout.includes("OS Hardware:")) {
    throw new Error(`Missing OS Hardware cutout readout: ${JSON.stringify(osReadout)}`);
  }

  // 1. Dynamic Island mode + Action button toast -> verify morph out of pill & Action Hits: 1.
  await clickElement(cdp, findByTestId("ks-cutout-mode-dynamic-island"), "Switch to Dynamic Island cutout");
  await waitForCondition(
    cdp,
    "Simulated Dynamic Island silhouette mounted",
    () => Boolean(document.querySelector('[data-testid="ks-simulated-cutout-silhouette"]'))
  );
  await clickElement(cdp, findByTestId("ks-island-toast-action"), "Trigger Island Toast with Action");
  await waitForCondition(
    cdp,
    "Island Toast shell mounted",
    () => Boolean(document.querySelector('[data-testid="ks-island-toast-viewport-shell"]'))
  );
  await new Promise((r) => setTimeout(r, 450));
  const politeCheck = await evalJs(
    cdp,
    `(() => {
      const shell = document.querySelector('[data-testid="ks-island-toast-viewport-shell"]');
      const pill = document.querySelector('[data-testid="ks-simulated-cutout-silhouette"]');
      const sr = shell.getBoundingClientRect();
      const pr = pill.getBoundingClientRect();
      return {
        role: shell.getAttribute('role'),
        live: shell.getAttribute('aria-live'),
        width: sr.width,
        height: sr.height,
        topDiff: Math.abs(sr.top - pr.top),
        engulfsPill: sr.left <= pr.left + 1 && sr.right >= pr.right - 1 && sr.height > pr.height + 20,
      };
    })()`
  );
  if (politeCheck.role !== "status" || politeCheck.live !== "polite" || !politeCheck.engulfsPill) {
    throw new Error(`Dynamic Island polite toast check failed: ${JSON.stringify(politeCheck)}`);
  }
  await capturePng(cdp, qaDir, "web-island-dynamic-island-action");

  await clickElement(cdp, findByTestId("ks-island-toast-viewport-action"), "Press Island Toast Action (Undo)");
  await waitForCondition(
    cdp,
    "Action Hits incremented to 1",
    () => document.querySelector('[data-testid="ks-island-action-hits"]')?.textContent?.includes("Action Hits: 1")
  );
  await new Promise((r) => setTimeout(r, 400));

  // 2. Error toast -> verify ARIA role="alert" + aria-live="assertive" + MacBook Notch mode.
  await clickElement(cdp, findByTestId("ks-cutout-mode-macbook-notch"), "Switch to MacBook Notch cutout");
  await clickElement(cdp, findByTestId("ks-island-toast-error"), "Trigger Island Error toast");
  await waitForCondition(
    cdp,
    "Assertive Island Error toast mounted",
    () => document.querySelector('[data-testid="ks-island-toast-viewport-shell"]')?.getAttribute("role") === "alert"
  );
  await new Promise((r) => setTimeout(r, 450));
  const assertiveCheck = await evalJs(
    cdp,
    `(() => {
      const shell = document.querySelector('[data-testid="ks-island-toast-viewport-shell"]');
      const notch = document.querySelector('[data-testid="ks-simulated-cutout-silhouette"]');
      const sr = shell.getBoundingClientRect();
      const nr = notch.getBoundingClientRect();
      return {
        role: shell.getAttribute('role'),
        live: shell.getAttribute('aria-live'),
        dropsBelowNotch: sr.bottom > nr.bottom + 30,
      };
    })()`
  );
  if (assertiveCheck.role !== "alert" || assertiveCheck.live !== "assertive" || !assertiveCheck.dropsBelowNotch) {
    throw new Error(`MacBook Notch assertive toast check failed: ${JSON.stringify(assertiveCheck)}`);
  }
  await capturePng(cdp, qaDir, "web-island-macbook-notch-error");

  // 3. Punch-Hole + Liquid Glass -> verify floating capsule clears the punch-hole rect cleanly.
  await clickElement(cdp, findByTestId("ks-cutout-mode-punch-hole"), "Switch to Android Punch-Hole cutout");
  await clickElement(cdp, findByTestId("ks-island-toast-glass"), "Enable Liquid Glass surface");
  await clickElement(cdp, findByTestId("ks-island-toast-success"), "Trigger Glass Island Success");
  await new Promise((r) => setTimeout(r, 450));
  const punchCheck = await evalJs(
    cdp,
    `(() => {
      const shell = document.querySelector('[data-testid="ks-island-toast-viewport-shell"]');
      const hole = document.querySelector('[data-testid="ks-simulated-cutout-silhouette"]');
      const sr = shell.getBoundingClientRect();
      const hr = hole.getBoundingClientRect();
      return { shellTop: sr.top, holeBottom: hr.bottom, clearsHole: sr.top >= hr.bottom - 1 };
    })()`
  );
  if (!punchCheck.clearsHole) {
    throw new Error(`Punch-Hole floating capsule collided with cutout: ${JSON.stringify(punchCheck)}`);
  }
  await capturePng(cdp, qaDir, "web-island-punch-hole-glass");

  // 4. Rapid mid-flight retargeting & Reduced Motion cross-fade.
  await clickElement(cdp, findByTestId("ks-island-toast-glass"), "Disable Glass for obsidian Dynamic Island");
  await clickElement(cdp, findByTestId("ks-cutout-mode-dynamic-island"), "Back to Dynamic Island");
  await clickElement(cdp, findByTestId("ks-island-toast-retarget"), "Trigger Rapid Retarget");
  await new Promise((r) => setTimeout(r, 450));
  const retargetTitle = await evalJs(
    cdp,
    `document.querySelector('[data-testid="ks-island-toast-viewport-title"]')?.textContent || ''`
  );
  if (!retargetTitle.includes("Upload Complete")) {
    throw new Error(`Rapid retarget did not settle on second toast: ${JSON.stringify(retargetTitle)}`);
  }
  await capturePng(cdp, qaDir, "web-island-retarget-settled");

  await clickElement(cdp, findByTestId("ks-island-toast-reduced-motion"), "Toggle Reduced Motion ON");
  await clickElement(cdp, findByTestId("ks-island-toast-info"), "Trigger Reduced Motion Island Info");
  await new Promise((r) => setTimeout(r, 150));
  await clickElement(cdp, findByTestId("ks-island-toast-clear"), "Dismiss Island Toast");
  await waitForCondition(
    cdp,
    "Island Toast dismissed cleanly",
    () => !document.querySelector('[data-testid="ks-island-toast-viewport-shell"]')
  );
  await clickElement(cdp, findByTestId("ks-island-toast-reduced-motion"), "Toggle Reduced Motion OFF");
  await clickElement(cdp, findByTestId("ks-cutout-mode-live"), "Restore Live OS cutout mode");
}
