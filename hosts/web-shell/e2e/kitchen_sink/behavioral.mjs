/**
 * Deep behavioral Chrome CDP E2E + Desktop (1280x840) / Mobile (390x844) screenshot QA suite
 * for `KitchenSinkApp` (`/?app=kitchen-sink&ws=off`).
 *
 * Called by `run.mjs` (Section 3) and optionally captures full section + overlay PNGs into
 * `process.env.NV_KS_QA_DIR` (e.g. `/tmp/ks-qa`) for visual inspection.
 */

import { runCloseRequestFallbackSuite } from "./close_request.mjs";
import { runCollectionSuite } from "./collection.mjs";
import { runDockSuite } from "./dock.mjs";
import { runDynamicTypeBehavioralSuite } from "./dynamic_type.mjs";
import { runForcedColorsBehavioralSuite } from "./forced_colors.mjs";
import { runInspectorBehavioralSuite } from "./inspector.mjs";
import { capturePng, setViewport } from "./helpers.mjs";
import { runOverviewSection } from "./overview.mjs";
import { runFormsAndSelectionSection } from "./forms_selection.mjs";
import { runOverlaysSection } from "./overlays.mjs";
import { runLayoutAndDndSection } from "./layout_dnd.mjs";
import { runMotionAndMobileSection } from "./mobile.mjs";
import { runSoftKeyboardSuite } from "./soft_keyboard.mjs";

export { capturePng, setViewport };

export async function runKitchenSinkBehavioralSuite({
  cdp,
  baseUrl,
  evalJs,
  waitForCondition,
  clickElement,
  pressKey,
  qaDir = process.env.NV_KS_QA_DIR || "",
}) {
  const ctx = { cdp, evalJs, waitForCondition, clickElement, pressKey, qaDir };

  await setViewport(cdp, 1280, 840, false);

  await runOverviewSection(ctx);
  await runFormsAndSelectionSection(ctx);
  await runOverlaysSection(ctx);
  await runLayoutAndDndSection(ctx);
  await runDockSuite(ctx);
  await setViewport(cdp, 1280, 840, false);
  await runCollectionSuite(ctx);
  await setViewport(cdp, 1280, 840, false);
  await runMotionAndMobileSection(ctx);

  await runDynamicTypeBehavioralSuite({
    cdp,
    evalJs,
    waitForCondition,
    clickElement,
    setViewport,
    capturePng,
    qaDir,
  });

  await runForcedColorsBehavioralSuite({
    cdp,
    evalJs,
    waitForCondition,
    clickElement,
    pressKey,
    capturePng,
    qaDir,
  });

  // These two reload the page; the Inspector step below navigates afresh.
  await runSoftKeyboardSuite(ctx);

  if (baseUrl) await runCloseRequestFallbackSuite({ ...ctx, baseUrl, url: "?app=kitchen-sink&ws=off&reset=1" });

  // Inspector is opt-in (`inspector` feature, included in `dev`, omitted from production bundles).
  if (baseUrl) {
    await cdp.send("Page.navigate", { url: `${baseUrl}/?app=kitchen-sink&ws=off&bundle=dev` });
    await waitForCondition(
      cdp,
      "dev bundle mounted KitchenSinkApp for Inspector behavioral suite",
      () =>
        window.__nvBundle === "dev" &&
        window.__nvController?.app_name === "KitchenSinkApp" &&
        typeof window.__nvController?.inspector_flags === "function"
    );
  }

  await runInspectorBehavioralSuite({
    cdp,
    evalJs,
    waitForCondition,
    clickElement,
    pressKey,
  });

  // Verify `WebAppController::unmount()` tears down an active Inspector ShadowRoot host synchronously
  // while the `dev` bundle (with `inspector` enabled) is mounted, then restore the production
  // `kitchen-sink` bundle so subsequent suites verify production code.
  if (baseUrl) {
    const unmountInspector = await evalJs(
      cdp,
      `(() => {
        window.__nvController.set_inspector_flags(0x1f);
        const before = Boolean(document.querySelector('body > [data-nv-inspector-host]'));
        window.__nvController.unmount();
        const after = Boolean(document.querySelector('[data-nv-inspector-host]'));
        const flagsAfter = window.__nvController.inspector_flags();
        return { before, after, flagsAfter };
      })()`
    );
    if (!unmountInspector.before || unmountInspector.after || unmountInspector.flagsAfter !== 0) {
      throw new Error(
        `Expected unmount() to tear down active inspector ShadowRoot, got ${JSON.stringify(unmountInspector)}`
      );
    }
    console.log("    PASS WebAppController.unmount() synchronously tore down active Inspector ShadowRoot");

    await cdp.send("Page.navigate", { url: `${baseUrl}/?app=kitchen-sink&ws=off&reset=1` });
    await waitForCondition(
      cdp,
      "production kitchen-sink bundle restored after Inspector behavioral suite",
      () =>
        window.__nvBundle === "kitchen-sink" &&
        window.__nvController?.app_name === "KitchenSinkApp"
    );
  }
}
