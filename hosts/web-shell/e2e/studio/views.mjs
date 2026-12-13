/**
 * Suites [3/7], [4/7], & [5/7]: Kitchen Sink Gallery, Studio Docs View, and Studio Workbench View.
 */

import { evalJs } from "../cdp.mjs";
import { runCameraWebSuite } from "../platform/camera.mjs";
import { runCloseRequestSuite } from "../kitchen_sink/close_request.mjs";
import { runKitchenSinkBehavioralSuite } from "../kitchen_sink/behavioral.mjs";
import { runTvGamepadE2eSuite } from "../platform/tv_gamepad.mjs";
import {
  assertNonCollapsedAndNonOverlapping,
  clickElement,
  findByTestId,
  pressKey,
  typeIntoInput,
  waitForCondition,
} from "../helpers.mjs";

export async function runKitchenSinkAndStudioViewSuites({ cdp, baseUrl }) {
  // =========================================================================
  // 3. Kitchen Sink Gallery (`/?app=kitchen-sink&ws=off`)
  // =========================================================================
  console.log("==> [3/7] Testing Kitchen Sink Gallery (?app=kitchen-sink&ws=off)...");
  await cdp.send("Page.navigate", { url: `${baseUrl}/?app=kitchen-sink&ws=off&reset=1` });
  await waitForCondition(
    cdp,
    "production kitchen-sink bundle loaded (kitchen-sink exports only: no studio or dev probes)",
    () => {
      const m = window.__nvWasmMod;
      return (
        window.__nvBundle === "kitchen-sink" &&
        typeof m?.start_kitchen_sink_app === "function" &&
        m.start_studio_workspace_app === undefined &&
        m.run_semantic_style_hydration_probe === undefined &&
        m.run_hostile_frame_probe === undefined &&
        m.panic_probe === undefined
      );
    }
  );

  await waitForCondition(
    cdp,
    "KitchenSinkApp mounted with Overview & Primitives and Count: 0",
    () => {
      const ctrl = window.__nvController;
      const text = document.getElementById("app")?.innerText || "";
      return (
        ctrl &&
        ctrl.app_name === "KitchenSinkApp" &&
        text.includes("NV Kitchen Sink") &&
        text.includes("Overview & Primitives") &&
        text.includes("Count: 0") &&
        text.includes("Increment +") &&
        text.includes("Reset")
      );
    }
  );

  // Verify hosts/web-shell/build.sh staged Kitchen Sink's app assets/ at document-base-relative /assets/.
  const assetCheck = await evalJs(
    cdp,
    `fetch("assets/icons/house.svg").then(async (r) => ({ ok: r.ok, status: r.status, body: await r.text() }))`
  );
  if (!assetCheck?.ok || !assetCheck.body?.includes("<svg")) {
    throw new Error(
      `Expected staged Kitchen Sink asset at assets/icons/house.svg (got status=${assetCheck?.status})`
    );
  }

  // Click Increment + twice -> Count: 1 -> Count: 2
  await clickElement(cdp, findByTestId("ks-counter-inc"), "Kitchen Sink Increment + (1st click)");
  await waitForCondition(
    cdp,
    "Kitchen Sink counter incremented to Count: 1",
    () => (document.getElementById("app")?.innerText || "").includes("Count: 1")
  );

  await clickElement(cdp, findByTestId("ks-counter-inc"), "Kitchen Sink Increment + (2nd click)");
  await waitForCondition(
    cdp,
    "Kitchen Sink counter incremented to Count: 2",
    () => (document.getElementById("app")?.innerText || "").includes("Count: 2")
  );

  // Click Reset -> Count: 0
  await clickElement(cdp, findByTestId("ks-counter-reset"), "Kitchen Sink Reset");
  await waitForCondition(
    cdp,
    "Kitchen Sink counter reset to Count: 0",
    () => (document.getElementById("app")?.innerText || "").includes("Count: 0")
  );

  // Run deep behavioral Kitchen Sink suite (pseudo-states, ARIA ID parity, top-layer overlays,
  // pointer-captured SplitPane & BottomSheet drags, controlled VirtualList scroll).
  await runKitchenSinkBehavioralSuite({
    cdp,
    baseUrl,
    evalJs,
    waitForCondition,
    clickElement,
    pressKey,
  });

  // Navigate to Overlays & fire a Success toast
  await clickElement(cdp, findByTestId("ks-nav-overlays"), "Navigate to Overlays section");
  await waitForCondition(
    cdp,
    "Overlays section mounted",
    () => (document.getElementById("app")?.innerText || "").includes("ToastProvider")
  );
  await clickElement(cdp, findByTestId("ks-toast-success"), "Fire Success Toast");
  await waitForCondition(
    cdp,
    "Success toast rendered in ToastViewport",
    () => (document.getElementById("app")?.innerText || "").includes("Build Verified")
  );
  await runCloseRequestSuite({ cdp, evalJs, waitForCondition, clickElement, pressKey });

  // Navigate to Motion & Resilience -> Trigger ErrorBoundary -> Verify Fallback -> Retry recovery!
  await clickElement(cdp, findByTestId("ks-nav-motion"), "Navigate to Motion & Resilience section");
  await waitForCondition(
    cdp,
    "Motion & Resilience section mounted",
    () => (document.getElementById("app")?.innerText || "").includes("UiErrorBoundary Subtree Isolation")
  );
  await clickElement(cdp, findByTestId("ks-trigger-error"), "Trigger Subtree Error");
  await waitForCondition(
    cdp,
    "UiErrorBoundary caught subtree error without crashing gallery",
    () => {
      const text = document.getElementById("app")?.innerText || "";
      return (
        text.includes("Subtree Error Caught") &&
        text.includes("Origin:") &&
        text.includes("NV Kitchen Sink")
      );
    }
  );
  await clickElement(cdp, findByTestId("ks-error-boundary-retry"), "Retry ErrorBoundary");
  await waitForCondition(
    cdp,
    "UiErrorBoundary recovered cleanly on Retry",
    () => (document.getElementById("app")?.innerText || "").includes("Protected subtree is mounted and operational.")
  );
  await runCameraWebSuite({ cdp, evalJs, waitForCondition, clickElement });

  console.log("    PASS Kitchen Sink Gallery (Counter, Overlays/Toast, Motion/UiErrorBoundary recovery, Camera Web)");

  await runTvGamepadE2eSuite({
    cdp,
    baseUrl,
    evalJs,
    waitForCondition,
    clickElement,
    pressKey,
    typeIntoInput,
  });

  // Verify `WebAppController::unmount()` tears down an active Inspector ShadowRoot host synchronously.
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
    throw new Error(`Expected unmount() to tear down active inspector ShadowRoot, got ${JSON.stringify(unmountInspector)}`);
  }
  console.log("    PASS WebAppController.unmount() synchronously tore down active Inspector ShadowRoot");

  // =========================================================================
  // 4. Studio Docs View (`ActiveView::Docs`)
  // =========================================================================
  console.log("==> [4/7] Testing Studio Docs View (ActiveView::Docs)...");
  await cdp.send("Page.navigate", { url: `${baseUrl}/?app=studio&ws=off` });
  await waitForCondition(
    cdp,
    "StudioWorkspaceApp remounted with nav-docs and nav-workbench",
    () =>
      window.__nvController?.app_name === "StudioWorkspaceApp" &&
      Boolean(document.querySelector('[data-testid="nav-docs"]')) &&
      Boolean(document.querySelector('[data-testid="nav-workbench"]'))
  );

  await clickElement(cdp, `document.querySelector('[data-testid="nav-docs"]')`, "nav-docs");
  await waitForCondition(
    cdp,
    "Docs view rendered seeded RFC-042 and Release Checklist docs",
    () => {
      const hdr = document.querySelector('[data-testid="docs-header"]')?.innerText || "";
      const list = document.querySelector('[data-testid="docs-blocks-list"]')?.innerText || "";
      return (
        Boolean(document.querySelector('[data-testid="doc-tab-1"]')) &&
        Boolean(document.querySelector('[data-testid="doc-tab-2"]')) &&
        hdr.includes("7 blocks | 1/2 checks") &&
        list.includes("RFC-042: Zero-Copy NvSceneView") &&
        list.includes("Enable crash-safe Frame-0 NV02 + StateFile local persistence in Studio")
      );
    }
  );

  // Switch to second seeded doc and back to RFC-042.
  await clickElement(cdp, `document.querySelector('[data-testid="doc-tab-2"]')`, "doc-tab-2");
  await waitForCondition(
    cdp,
    "Switched to Release Checklist: v1.0 seeded doc",
    () => {
      const text = document.getElementById("app")?.innerText || "";
      return text.includes("Pre-Flight Gates") && text.includes("8 blocks | 2/3 checks");
    }
  );
  await clickElement(cdp, `document.querySelector('[data-testid="doc-tab-1"]')`, "doc-tab-1");
  await waitForCondition(
    cdp,
    "Switched back to RFC-042 seeded doc",
    () => (document.querySelector('[data-testid="docs-header"]')?.innerText || "").includes("7 blocks | 1/2 checks")
  );

  // Add a new block via the Docs composer.
  const addedBlockDraft = "Stream binary NvWireFrame deltas over WebSocket";
  await typeIntoInput(
    cdp,
    `document.querySelector('[data-testid="doc-new-block-input"]')`,
    addedBlockDraft,
    "doc-new-block-input"
  );
  await clickElement(
    cdp,
    `document.querySelector('[data-testid="doc-new-block-submit"]')`,
    "doc-new-block-submit"
  );
  await waitForCondition(
    cdp,
    "New block #16 appended to RFC-042 doc",
    () => {
      const hdr = document.querySelector('[data-testid="docs-header"]')?.innerText || "";
      const blk = document.querySelector('[data-testid="doc-block-16"]')?.innerText || "";
      return hdr.includes("8 blocks | 1/2 checks") && blk.includes("Stream binary NvWireFrame deltas over WebSocket");
    }
  );

  // Edit block #16 inline text and save.
  const editedBlockText = "Verified binary NvWireFrame WebSocket streaming";
  await clickElement(
    cdp,
    `document.querySelector('[data-testid="doc-block-edit-16"]')`,
    "doc-block-edit-16"
  );
  await waitForCondition(
    cdp,
    "Inline editor opened for block #16",
    () => Boolean(document.querySelector('[data-testid="doc-block-input-16"]'))
  );
  await typeIntoInput(
    cdp,
    `document.querySelector('[data-testid="doc-block-input-16"]')`,
    editedBlockText,
    "doc-block-input-16"
  );
  await clickElement(
    cdp,
    `document.querySelector('[data-testid="doc-block-save-16"]')`,
    "doc-block-save-16"
  );
  await waitForCondition(
    cdp,
    "Edited block #16 saved and inline input closed",
    () =>
      !document.querySelector('[data-testid="doc-block-input-16"]') &&
      (document.querySelector('[data-testid="doc-block-16"]')?.innerText || "").includes(
        "Verified binary NvWireFrame WebSocket streaming"
      )
  );

  // Toggle unchecked checklist item #7 -> [x] (2/2 checks).
  await clickElement(cdp, `document.querySelector('[data-testid="doc-check-7"]')`, "doc-check-7");
  await waitForCondition(
    cdp,
    "Checklist item #7 toggled to [x] (2/2 checks)",
    () => {
      const hdr = document.querySelector('[data-testid="docs-header"]')?.innerText || "";
      const chk = document.querySelector('[data-testid="doc-check-7"]')?.innerText || "";
      return chk.includes("[x]") && hdr.includes("2/2 checks");
    }
  );

  // Reorder block #16 up above block #7 and verify DOM order changed.
  const orderBefore = await evalJs(
    cdp,
    `Array.from(document.querySelectorAll('[data-testid="docs-blocks-list"] [data-testid^="doc-block-"]'))
      .map((el) => el.getAttribute('data-testid'))
      .filter((id) => /^doc-block-\\d+$/.test(id))`
  );
  if (!(orderBefore.indexOf("doc-block-7") >= 0 && orderBefore.indexOf("doc-block-7") < orderBefore.indexOf("doc-block-16"))) {
    throw new Error(`Unexpected block order before reorder: ${JSON.stringify(orderBefore)}`);
  }
  await clickElement(
    cdp,
    `document.querySelector('[data-testid="doc-block-up-16"]')`,
    "doc-block-up-16"
  );
  await waitForCondition(
    cdp,
    "Block #16 reordered above block #7",
    () => {
      const ids = Array.from(
        document.querySelectorAll('[data-testid="docs-blocks-list"] [data-testid^="doc-block-"]')
      )
        .map((el) => el.getAttribute("data-testid"))
        .filter((id) => /^doc-block-\d+$/.test(id));
      const idx16 = ids.indexOf("doc-block-16");
      const idx7 = ids.indexOf("doc-block-7");
      return idx16 >= 0 && idx7 >= 0 && idx16 < idx7;
    }
  );

  // Export Markdown and assert full structure, checked item, edited text, and reordered sequence.
  await clickElement(cdp, `document.querySelector('[data-testid="doc-export-md"]')`, "doc-export-md");
  await waitForCondition(
    cdp,
    "Markdown export preview rendered with edited & reordered blocks",
    () => {
      const md = document.querySelector('[data-testid="doc-markdown-preview"]')?.innerText || "";
      return (
        md.includes("MARKDOWN EXPORT") &&
        md.includes("# RFC-042: Zero-Copy NvSceneView") &&
        md.includes("- [x] Enable crash-safe Frame-0 NV02 + StateFile local persistence in Studio") &&
        md.includes("Verified binary NvWireFrame WebSocket streaming")
      );
    }
  );
  const mdText = await evalJs(
    cdp,
    `document.querySelector('[data-testid="doc-markdown-preview"]')?.innerText || ''`
  );
  const editedPos = mdText.indexOf(editedBlockText);
  const checkPos = mdText.indexOf("- [x] Enable crash-safe Frame-0 NV02");
  if (!(editedPos >= 0 && checkPos > editedPos)) {
    throw new Error(
      `Markdown export did not reflect block reorder (editedPos=${editedPos}, checkPos=${checkPos}):\n${mdText}`
    );
  }
  console.log(
    "    PASS Studio Docs View (seeded docs, tab switch, add/edit block, checklist toggle, reorder, Markdown export)"
  );

  // =========================================================================
  // 5. Studio Workbench View (`ActiveView::Workbench`)
  // =========================================================================
  console.log("==> [5/7] Testing Studio Workbench View (ActiveView::Workbench)...");
  await clickElement(
    cdp,
    `document.querySelector('[data-testid="nav-workbench"]')`,
    "nav-workbench"
  );
  await waitForCondition(
    cdp,
    "Workbench view rendered with 3 viewport presets and 9 connected host cards",
    () => {
      const grid = document.querySelector('[data-testid="wb-viewport-grid"]');
      const hosts = document.querySelectorAll('[data-testid^="wb-host-"]');
      return (
        grid?.getAttribute("data-workbench-preset") === "all" &&
        Boolean(document.querySelector('[data-testid="wb-frame-desktop"]')) &&
        Boolean(document.querySelector('[data-testid="wb-frame-tablet"]')) &&
        Boolean(document.querySelector('[data-testid="wb-frame-mobile"]')) &&
        Boolean(document.querySelector('[data-testid="wb-telemetry-banner"]')) &&
        hosts.length === 9
      );
    }
  );

  const wbAllGeom = await evalJs(
    cdp,
    `(() => {
      const readRect = (el) => {
        const r = el.getBoundingClientRect();
        return {
          id: el.getAttribute('data-testid'),
          left: Math.round(r.left),
          top: Math.round(r.top),
          right: Math.round(r.right),
          bottom: Math.round(r.bottom),
          w: Math.round(r.width),
          h: Math.round(r.height),
        };
      };
      const frames = ['wb-frame-desktop', 'wb-frame-tablet', 'wb-frame-mobile']
        .map((id) => readRect(document.querySelector('[data-testid="' + id + '"]')));
      const hosts = Array.from(document.querySelectorAll('[data-testid^="wb-host-"]')).map(readRect);
      return { frames, hosts };
    })()`
  );
  assertNonCollapsedAndNonOverlapping(wbAllGeom.frames, 80, 60, "workbench viewport frames (all)");
  assertNonCollapsedAndNonOverlapping(wbAllGeom.hosts, 80, 35, "workbench 9 host-matrix cards");

  // Cycle viewport presets: Desktop -> Tablet -> Mobile -> All.
  for (const [btnId, presetName, expectedFrame, absentFrames] of [
    ["wb-preset-desktop", "desktop", "wb-frame-desktop", ["wb-frame-tablet", "wb-frame-mobile"]],
    ["wb-preset-tablet", "tablet", "wb-frame-tablet", ["wb-frame-desktop", "wb-frame-mobile"]],
    ["wb-preset-mobile", "mobile", "wb-frame-mobile", ["wb-frame-desktop", "wb-frame-tablet"]],
  ]) {
    await clickElement(cdp, `document.querySelector('[data-testid="${btnId}"]')`, btnId);
    await waitForCondition(
      cdp,
      `Workbench preset switched to ${presetName}`,
      `() => {
        const grid = document.querySelector('[data-testid="wb-viewport-grid"]');
        const active = document.querySelector('[data-testid="${expectedFrame}"]');
        const absentOk = ${JSON.stringify(absentFrames)}.every(
          (id) => !document.querySelector('[data-testid="' + id + '"]')
        );
        if (!grid || !active || !absentOk) return false;
        const r = active.getBoundingClientRect();
        return grid.getAttribute('data-workbench-preset') === ${JSON.stringify(presetName)} && r.width > 120 && r.height > 60;
      }`
    );
  }

  await clickElement(cdp, `document.querySelector('[data-testid="wb-preset-all"]')`, "wb-preset-all");
  await waitForCondition(
    cdp,
    "Workbench preset restored to all (3) frames",
    () =>
      document.querySelector('[data-testid="wb-viewport-grid"]')?.getAttribute("data-workbench-preset") ===
        "all" &&
      Boolean(document.querySelector('[data-testid="wb-frame-desktop"]')) &&
      Boolean(document.querySelector('[data-testid="wb-frame-tablet"]')) &&
      Boolean(document.querySelector('[data-testid="wb-frame-mobile"]'))
  );

  // Toggle device chrome off/on and select a host card to verify interactivity.
  await clickElement(
    cdp,
    `document.querySelector('[data-testid="wb-toggle-chrome"]')`,
    "wb-toggle-chrome (off)"
  );
  await waitForCondition(
    cdp,
    "Workbench device chrome toggled off",
    () => !(document.querySelector('[data-testid="wb-frame-desktop"]')?.innerText || "").includes("1280x800")
  );
  await clickElement(
    cdp,
    `document.querySelector('[data-testid="wb-toggle-chrome"]')`,
    "wb-toggle-chrome (on)"
  );
  await waitForCondition(
    cdp,
    "Workbench device chrome restored",
    () => (document.querySelector('[data-testid="wb-frame-desktop"]')?.innerText || "").includes("1280x800")
  );
  await clickElement(
    cdp,
    `document.querySelector('[data-testid^="wb-host-"]')`,
    "workbench first host card"
  );
  console.log(
    `    PASS Studio Workbench View (presets all/desktop/tablet/mobile, 3 frames + 9 host cards non-collapsed & non-overlapping)`
  );

  await runStudioStoragePersistenceSuite({ cdp, baseUrl });
}

/**
 * Verifies real browser `window.localStorage` persistence through `nativeview-storage-web`
 * (`BrowserLocalStorageDriver` / `nv:kv:v1:studio_workspace:*`) across a full page reload,
 * independent of the shell's `nv:snap:`/`nv:state:` snapshot keys.
 */
export async function runStudioStoragePersistenceSuite({ cdp, baseUrl }) {
  console.log("==> Testing Studio BrowserLocalStorageDriver persistence across reload...");
  const kvPrefix = "nv:kv:v1:studio_workspace:";
  const persistedBlockText = "Persisted via BrowserLocalStorageDriver";

  // 1. Clean reset via `?reset=1` clears any stale KV entries.
  await cdp.send("Page.navigate", { url: `${baseUrl}/?app=studio&ws=off&reset=1` });
  await waitForCondition(
    cdp,
    "Studio mounted cleanly after ?reset=1",
    () =>
      window.__nvBundle === "studio" &&
      window.__nvController?.app_name === "StudioWorkspaceApp" &&
      Boolean(document.querySelector('[data-testid="nav-docs"]')) &&
      Boolean(document.querySelector('[data-testid="nav-workbench"]'))
  );

  const keysAfterReset = await evalJs(
    cdp,
    `Object.keys(localStorage).filter((k) => k.startsWith(${JSON.stringify(kvPrefix)}))`
  );
  if (keysAfterReset.length !== 0) {
    throw new Error(`Expected ?reset=1 to clear ${kvPrefix}*, got ${JSON.stringify(keysAfterReset)}`);
  }

  // 2. Mutate Studio state in Docs and switch active view to Workbench so BrowserStorage commits.
  await clickElement(cdp, `document.querySelector('[data-testid="nav-docs"]')`, "nav-docs");
  await waitForCondition(
    cdp,
    "Docs view mounted with clean seeded state",
    () => (document.querySelector('[data-testid="docs-header"]')?.innerText || "").includes("7 blocks | 1/2 checks")
  );
  await typeIntoInput(
    cdp,
    `document.querySelector('[data-testid="doc-new-block-input"]')`,
    persistedBlockText,
    "doc-new-block-input"
  );
  await clickElement(
    cdp,
    `document.querySelector('[data-testid="doc-new-block-submit"]')`,
    "doc-new-block-submit"
  );
  await waitForCondition(
    cdp,
    "New block persisted in Docs",
    `() => (document.querySelector('[data-testid="docs-blocks-list"]')?.innerText || "").includes(${JSON.stringify(persistedBlockText)})`
  );
  await clickElement(cdp, `document.querySelector('[data-testid="doc-check-7"]')`, "doc-check-7");
  await waitForCondition(
    cdp,
    "Checklist item toggled to 2/2 checks",
    () => (document.querySelector('[data-testid="docs-header"]')?.innerText || "").includes("2/2 checks")
  );
  await clickElement(cdp, `document.querySelector('[data-testid="nav-workbench"]')`, "nav-workbench");
  await waitForCondition(
    cdp,
    "Workbench view active and BrowserStorage committed nv:kv:v1:studio_workspace:* keys",
    `() => Boolean(document.querySelector('[data-testid="wb-viewport-grid"]')) &&
      Object.keys(localStorage).filter((k) => k.startsWith(${JSON.stringify(kvPrefix)})).length >= 5`
  );

  // 3. Remove shell snapshot keys so ONLY `nativeview-storage-web`'s `nv:kv:v1:studio_workspace:*`
  //    entries can restore state, then perform a full page reload.
  const kvSnapshot = await evalJs(
    cdp,
    `(() => {
      for (const k of Object.keys(localStorage)) {
        if (k.startsWith('nv:snap:') || k.startsWith('nv:state:')) {
          localStorage.removeItem(k);
        }
      }
      const entries = Object.keys(localStorage)
        .filter((k) => k.startsWith(${JSON.stringify(kvPrefix)}))
        .map((k) => [k, localStorage.getItem(k)]);
      return entries;
    })()`
  );
  if (kvSnapshot.length < 5 || !kvSnapshot.every(([, v]) => typeof v === "string" && v.startsWith("v1:"))) {
    throw new Error(`Expected >= 5 v1:-prefixed BrowserStorage entries, got ${JSON.stringify(kvSnapshot)}`);
  }

  await cdp.send("Page.navigate", { url: `${baseUrl}/?app=studio&ws=off` });
  await waitForCondition(
    cdp,
    "Reloaded Studio rehydrated directly into Workbench from BrowserLocalStorageDriver",
    () =>
      window.__nvBundle === "studio" &&
      window.__nvController?.app_name === "StudioWorkspaceApp" &&
      Boolean(document.querySelector('[data-testid="wb-viewport-grid"]'))
  );

  await clickElement(cdp, `document.querySelector('[data-testid="nav-docs"]')`, "nav-docs after reload");
  await waitForCondition(
    cdp,
    "Reloaded Docs retained persisted block and 2/2 checks from BrowserLocalStorageDriver",
    `() => {
      const hdr = document.querySelector('[data-testid="docs-header"]')?.innerText || '';
      const list = document.querySelector('[data-testid="docs-blocks-list"]')?.innerText || '';
      return hdr.includes('8 blocks | 2/2 checks') && list.includes(${JSON.stringify(persistedBlockText)});
    }`
  );

  // 4. Clean up via `?reset=1` so subsequent suites start with empty localStorage.
  await cdp.send("Page.navigate", { url: `${baseUrl}/?app=studio&ws=off&reset=1` });
  await waitForCondition(
    cdp,
    "Final ?reset=1 cleared BrowserStorage keys and restored default Board",
    `() => window.__nvController?.app_name === 'StudioWorkspaceApp' &&
      Boolean(document.querySelector('[data-testid="board-search-input"]')) &&
      Object.keys(localStorage).filter((k) => k.startsWith(${JSON.stringify(kvPrefix)})).length === 0`
  );
  console.log("    PASS Studio BrowserLocalStorageDriver persistence across reload (5+ v1: keys, Workbench + Docs state restored, ?reset=1 cleared)");
}
