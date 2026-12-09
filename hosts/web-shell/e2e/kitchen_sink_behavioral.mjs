/**
 * Deep behavioral Chrome CDP E2E + Desktop (1280x840) / Mobile (390x844) screenshot QA suite
 * for `KitchenSinkApp` (`/?app=kitchen-sink&ws=off`).
 *
 * Called by `run.mjs` (Section 3) and optionally captures full section + overlay PNGs into
 * `process.env.NV_KS_QA_DIR` (e.g. `/tmp/ks-qa`) for visual inspection.
 */

import { runDynamicTypeBehavioralSuite } from "./dynamic_type_behavioral.mjs";
import { runForcedColorsBehavioralSuite } from "./forced_colors.mjs";
import { runInspectorBehavioralSuite } from "./inspector_behavioral.mjs";
import { capturePng, setViewport } from "./kitchen_sink/helpers.mjs";
import { runOverviewSection } from "./kitchen_sink/overview.mjs";
import { runFormsAndSelectionSection } from "./kitchen_sink/forms_selection.mjs";
import { runOverlaysSection } from "./kitchen_sink/overlays.mjs";
import { runLayoutAndDndSection } from "./kitchen_sink/layout_dnd.mjs";
import { runMotionAndMobileSection } from "./kitchen_sink/mobile.mjs";

export { capturePng, setViewport };

export async function runKitchenSinkBehavioralSuite({
  cdp,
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

  await runInspectorBehavioralSuite({
    cdp,
    evalJs,
    waitForCondition,
    clickElement,
    pressKey,
  });
}
