/**
 * Deep behavioral Chrome CDP E2E + Desktop (1280x840) / Mobile (390x844) screenshot QA suite
 * for `KitchenSinkApp` (`/?app=kitchen-sink&ws=off`).
 *
 * Called by `run.mjs` (Section 3) and optionally captures full section + overlay PNGs into
 * `process.env.NV_KS_QA_DIR` (e.g. `/tmp/ks-qa`) for visual inspection.
 */

import { runDynamicTypeBehavioralSuite } from "./dynamic_type.mjs";
import { runForcedColorsBehavioralSuite } from "./forced_colors.mjs";
import { runInspectorBehavioralSuite } from "./inspector.mjs";
import { capturePng, setViewport } from "./helpers.mjs";
import { runOverviewSection } from "./overview.mjs";
import { runFormsAndSelectionSection } from "./forms_selection.mjs";
import { runOverlaysSection } from "./overlays.mjs";
import { runLayoutAndDndSection } from "./layout_dnd.mjs";
import { runMotionAndMobileSection } from "./mobile.mjs";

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
}
