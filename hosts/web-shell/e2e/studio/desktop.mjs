/**
 * Suites [1/7] & [2/7]: Aether Workspace + NV Studio Desktop 1280x800 and
 * Responsive Mobile Portrait Resize (393x852 -> 1280x800).
 */

import fs from "node:fs";
import path from "node:path";
import { evalJs } from "../cdp.mjs";
import {
  assertIncludes,
  clickElement,
  getAppText,
  pressKey,
  typeIntoInput,
  waitForCondition,
} from "../helpers.mjs";

async function checkSyncError(cdp, baseUrl) {
  // A malformed URL throws synchronously, before any connection attempt.
  await cdp.send("Page.navigate", { url: `${baseUrl}/?app=studio&ws=off&sync=ws%3A%2F%2F%5B` });
  await waitForCondition(cdp, "Studio shows the WebSocket failure", () =>
    Boolean(document.querySelector('[data-testid="studio-sync-error"]')));
  const reason = await evalJs(cdp, `document.querySelector('[data-testid="studio-sync-error"]').textContent`);
  if (!/^browser transport error: WebSocket: SyntaxError: [^\r\n]+$/.test(reason) || /JsValue|wasm-function/.test(reason)) {
    throw new Error(`Expected one line with the WebSocket error name and message, got ${JSON.stringify(reason)}`);
  }
  console.log("    PASS Studio shows the WebSocket error without the JavaScript stack");
}

export async function runStudioDesktopAndResponsiveSuites({ cdp, baseUrl, screenshotPath }) {
  await checkSyncError(cdp, baseUrl);
  // =========================================================================
  // 1. Aether Workspace + NV Studio Desktop 1280x800 (`/?app=studio&ws=off`)
  // =========================================================================
  console.log("==> [1/7] Testing Aether Workspace + NV Studio Desktop 1280x800 (?app=studio&ws=off)...");
  await cdp.send("Page.navigate", { url: `${baseUrl}/?app=studio&ws=off` });
  await waitForCondition(
    cdp,
    "production studio bundle loaded (studio exports only: no counter or dev probes)",
    () => {
      const m = window.__nvWasmMod;
      return (
        window.__nvBundle === "studio" &&
        typeof m?.start_studio_workspace_app === "function" &&
        m.start_kitchen_sink_app === undefined &&
        m.run_semantic_style_hydration_probe === undefined &&
        m.run_hostile_frame_probe === undefined &&
        m.panic_probe === undefined
      );
    }
  );

  await waitForCondition(
    cdp,
    "StudioWorkspaceApp mounted with AETHER, Board, # engineering, NV STUDIO",
    () => {
      const ctrl = window.__nvController;
      const text = document.getElementById("app")?.innerText || "";
      return (
        ctrl &&
        ctrl.app_name === "StudioWorkspaceApp" &&
        text.includes("AETHER") &&
        text.includes("Board") &&
        text.includes("# engineering") &&
        text.includes("NV STUDIO") &&
        text.includes("AET-101")
      );
    }
  );

  const studioNodeCount = await evalJs(cdp, `window.__nvController.node_count()`);
  if (!(studioNodeCount > 20)) {
    throw new Error(`Expected Studio node_count > 20, got ${studioNodeCount}`);
  }

  const studioInitialText = await getAppText(cdp);
  for (const expected of [
    "AETHER",
    "Board",
    "# engineering",
    "NV STUDIO",
    "Issue Board",
    "AET-101",
    "Zero-copy EventRing ABI",
    "Done (1)",
    "X-Ray HUD: OFF",
    "Snapshot 1 / 1",
  ]) {
    assertIncludes(studioInitialText, expected, "studio initial render");
  }

  if (screenshotPath) {
    const shot = await cdp.send("Page.captureScreenshot", { format: "png" });
    fs.mkdirSync(path.dirname(screenshotPath), { recursive: true });
    fs.writeFileSync(screenshotPath, Buffer.from(shot.data, "base64"));
    console.log(`    Saved Studio screenshot: ${screenshotPath}`);
  }

  // 1a. Verify Image avatar `<img>` loaded with `naturalWidth > 0`, `object-fit: cover`, and `alt`.
  await waitForCondition(
    cdp,
    "Image avatar <img> loaded with naturalWidth > 0 and object-fit: cover",
    () => {
      const img = document.querySelector('img[data-testid="task-avatar-1"]');
      if (!img) return false;
      const style = getComputedStyle(img);
      return img.complete && img.naturalWidth > 0 && style.objectFit === "cover" && Boolean(img.alt);
    }
  );
  const avatarInfo = await evalJs(
    cdp,
    `(() => {
      const img = document.querySelector('img[data-testid="task-avatar-1"]');
      return { naturalWidth: img.naturalWidth, naturalHeight: img.naturalHeight, objectFit: getComputedStyle(img).objectFit, alt: img.alt };
    })()`
  );
  console.log(`    PASS Image avatar <img> (${avatarInfo.naturalWidth}x${avatarInfo.naturalHeight}, object-fit=${avatarInfo.objectFit}, alt=${avatarInfo.alt})`);

  // 1b. Board TextInput live search filter + clear
  await typeIntoInput(
    cdp,
    `document.querySelector('[data-testid="board-search-input"]')`,
    "AppKit",
    "board-search-input"
  );
  await waitForCondition(
    cdp,
    "Board search filtered to AET-102 and excluded AET-101",
    () => {
      const text = document.getElementById("app")?.innerText || "";
      return text.includes("AET-102") && !text.includes("AET-101");
    }
  );
  await clickElement(
    cdp,
    `document.querySelector('[data-testid="board-search-clear"]')`,
    "board-search-clear"
  );
  await waitForCondition(
    cdp,
    "Board search cleared and AET-101 restored",
    () => (document.getElementById("app")?.innerText || "").includes("AET-101")
  );

  // 1c. Board TextInput composer + Enter submit creates AET-105
  await typeIntoInput(
    cdp,
    `document.querySelector('[data-testid="board-new-task-input"]')`,
    "Ship Web Canvas E2E",
    "board-new-task-input"
  );
  await pressKey(cdp, { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
  await waitForCondition(
    cdp,
    "Board composer Enter submit created custom task AET-105",
    () => {
      const text = document.getElementById("app")?.innerText || "";
      return text.includes("AET-105") && text.includes("Ship Web Canvas E2E");
    }
  );

  // 1d. Click task status pill on AET-101 -> advances In Progress -> Done
  await clickElement(
    cdp,
    `document.querySelector('[data-testid="task-status-1"]')`,
    "task-status-1"
  );
  await waitForCondition(
    cdp,
    "AET-101 status advanced to Done (2)",
    () => {
      const text = document.getElementById("app")?.innerText || "";
      return text.includes("Done (2)") && text.includes("Status -> Done");
    }
  );

  // 1e. Real CDP Cmd+K / Ctrl+K palette open -> filter -> ArrowDown -> Enter -> Escape
  await pressKey(cdp, { key: "k", code: "KeyK", windowsVirtualKeyCode: 75, modifiers: 4 });
  await waitForCondition(
    cdp,
    "Cmd+K opened command palette via real CDP keyboard event",
    () => Boolean(document.querySelector('[data-testid="command-palette"]'))
  );
  await typeIntoInput(
    cdp,
    `document.querySelector('[data-testid="palette-input"]')`,
    "Accent:",
    "palette-input"
  );
  await waitForCondition(
    cdp,
    "Command palette filtered to Accent options",
    () => (document.querySelector('[data-testid="command-palette"]')?.innerText || "").includes("Violet")
  );
  // Fuzzy ranking depends on the label, so navigate to Violet in the displayed order.
  const violet = await evalJs(cdp, `[...document.querySelectorAll('[data-testid^="palette-item-"]')]
    .findIndex(item => item.innerText.includes("Accent: Violet"))`);
  if (violet < 1) throw new Error(`Expected Violet below the initial selection, got index ${violet}`);
  for (let i = 1; i <= violet; i++) {
    await pressKey(cdp, { key: "ArrowDown", code: "ArrowDown", windowsVirtualKeyCode: 40 });
    await waitForCondition(cdp, `ArrowDown selected palette item ${i}`,
      `() => document.querySelector('[data-testid="palette-item-${i}"]')?.innerText.includes("Enter")`);
  }
  await pressKey(cdp, { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
  await waitForCondition(
    cdp,
    "Command palette ArrowDown + Enter applied Accent -> Violet and closed",
    () => {
      const pal = document.querySelector('[data-testid="command-palette"]');
      const text = document.getElementById("app")?.innerText || "";
      return !pal && text.includes("Accent -> Violet");
    }
  );
  // Re-open with Ctrl+K and close with Escape
  await pressKey(cdp, { key: "k", code: "KeyK", windowsVirtualKeyCode: 75, modifiers: 2 });
  await waitForCondition(
    cdp,
    "Ctrl+K re-opened command palette",
    () => Boolean(document.querySelector('[data-testid="command-palette"]'))
  );
  await pressKey(cdp, { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await waitForCondition(
    cdp,
    "Escape closed command palette",
    () => !document.querySelector('[data-testid="command-palette"]')
  );
  console.log("    PASS Cmd+K / Ctrl+K palette (open, filter, ArrowDown, Enter, Escape)");

  // 1f. `# engineering` channel view + chat composer TextInput Enter submit
  await clickElement(
    cdp,
    `document.querySelector('[data-testid="nav-engineering"]')`,
    "nav-engineering"
  );
  await waitForCondition(
    cdp,
    "# engineering channel view rendered",
    () => {
      const text = document.getElementById("app")?.innerText || "";
      return text.includes("Single ABI drives all 4 hosts!") && text.includes("QUICK REPLY");
    }
  );
  await typeIntoInput(
    cdp,
    `document.querySelector('[data-testid="chat-composer-input"]')`,
    "Live from Web WASM!",
    "chat-composer-input"
  );
  await pressKey(cdp, { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
  await waitForCondition(
    cdp,
    "Chat composer Enter submit posted message",
    () => (document.getElementById("app")?.innerText || "").includes("Live from Web WASM!")
  );

  // 1g. Islands view `<Island>` bus broadcast
  await clickElement(cdp, `document.querySelector('[data-testid="nav-islands"]')`, "nav-islands");
  await waitForCondition(
    cdp,
    "Islands view rendered",
    () => Boolean(document.querySelector('[data-testid="islands-summary"]'))
  );
  await clickElement(
    cdp,
    `document.querySelector('[data-testid="island-bus-theme"]')`,
    "island-bus-theme"
  );
  await waitForCondition(
    cdp,
    "Islands NvChannelBus theme broadcast recorded",
    () => (document.querySelector('[data-testid="islands-summary"]')?.innerText || "").includes("Bus: 1 tx")
  );
  console.log("    PASS Islands view (NvChannelBus broadcast)");

  // 1h. 100k Stream view jump #50k and #99,999
  await clickElement(cdp, `document.querySelector('[data-testid="nav-stream"]')`, "nav-stream");
  await waitForCondition(
    cdp,
    "100k Stream view rendered",
    () => Boolean(document.querySelector('[data-testid="stream-viewport"]'))
  );
  await clickElement(
    cdp,
    `document.querySelector('[data-testid="stream-jump-50k"]')`,
    "stream-jump-50k"
  );
  await waitForCondition(
    cdp,
    "100k Stream jumped to #50k (STR-50000)",
    () => (document.getElementById("app")?.innerText || "").includes("STR-50000")
  );
  await clickElement(
    cdp,
    `document.querySelector('[data-testid="stream-jump-end"]')`,
    "stream-jump-end"
  );
  await waitForCondition(
    cdp,
    "100k Stream jumped to #99,999 (STR-99999)",
    () => (document.getElementById("app")?.innerText || "").includes("STR-99999")
  );
  console.log("    PASS 100k Stream view (#50k -> STR-50000, #99,999 -> STR-99999)");

  // 1i. Metrics view `<canvas>` NV_DRAW1 non-blank painted pixel verification
  await clickElement(cdp, `document.querySelector('[data-testid="nav-metrics"]')`, "nav-metrics");
  await waitForCondition(
    cdp,
    "Metrics <canvas> rendered with NV_DRAW1 draw ops",
    () => {
      const c = document.querySelector('canvas[data-testid="metrics-sparkline-canvas"]');
      return Boolean(c && c.width > 0 && c.height > 0 && Number(c.getAttribute("data-nv-draw-ops")) > 0);
    }
  );
  const canvasCheck = await evalJs(
    cdp,
    `(() => {
      const c = document.querySelector('canvas[data-testid="metrics-sparkline-canvas"]');
      const ctx = c.getContext('2d');
      const img = ctx.getImageData(0, 0, c.width, c.height).data;
      let nonTransparent = 0;
      const colors = new Set();
      for (let i = 0; i < img.length; i += 4) {
        if (img[i + 3] > 0) {
          nonTransparent++;
          if (colors.size < 32) {
            colors.add((img[i] << 16) | (img[i + 1] << 8) | img[i + 2]);
          }
        }
      }
      return {
        width: c.width,
        height: c.height,
        drawOps: Number(c.getAttribute('data-nv-draw-ops') || 0),
        nonTransparent,
        distinctColors: colors.size,
      };
    })()`
  );
  if (!(canvasCheck.nonTransparent > 100 && canvasCheck.distinctColors >= 2)) {
    throw new Error(
      `Metrics <canvas> did not paint non-blank vector pixels: ${JSON.stringify(canvasCheck)}`
    );
  }
  console.log(
    `    PASS Metrics <canvas> NV_DRAW1 (${canvasCheck.width}x${canvasCheck.height}px, ops=${canvasCheck.drawOps}, painted=${canvasCheck.nonTransparent}px, colors=${canvasCheck.distinctColors})`
  );

  // 1j. X-Ray toggle + deterministic time-travel Undo / First
  await clickElement(cdp, `document.querySelector('[data-testid="toggle-xray"]')`, "toggle-xray");
  await waitForCondition(
    cdp,
    "X-Ray HUD toggled ON",
    () => (document.getElementById("app")?.innerText || "").includes("X-Ray HUD: ON")
  );
  await clickElement(cdp, `document.querySelector('[data-testid="tt-undo"]')`, "tt-undo");
  await waitForCondition(
    cdp,
    "Time-travel Undo restored X-Ray HUD: OFF",
    () => (document.getElementById("app")?.innerText || "").includes("X-Ray HUD: OFF")
  );
  await clickElement(cdp, `document.querySelector('[data-testid="tt-first"]')`, "tt-first");
  await waitForCondition(
    cdp,
    "Time-travel << #1 restored Issue Board",
    () => {
      const text = document.getElementById("app")?.innerText || "";
      return text.includes("Issue Board") && text.includes("Done (1)");
    }
  );

  console.log(
    `    PASS Studio Workspace Desktop (nodes=${studioNodeCount}, Board, Images, TextInput, Cmd+K, Islands, 100k Stream, Metrics Canvas, Time-Travel)`
  );

  // =========================================================================
  // 2. Responsive Mobile Portrait Resize (`393x852`, < 620pt breakpoint)
  // =========================================================================
  console.log("==> [2/7] Testing Responsive Mobile Portrait Resize (393x852 -> 1280x800)...");
  await cdp.send("Emulation.setDeviceMetricsOverride", {
    width: 393,
    height: 852,
    deviceScaleFactor: 3,
    mobile: true,
  });
  await waitForCondition(
    cdp,
    "Studio Workspace dynamically collapsed to mobile layout (mobile-top-bar visible)",
    () => {
      const topBar = document.querySelector('[data-testid="mobile-top-bar"]');
      const desktopSidebar = document.querySelector('[data-testid="desktop-sidebar"]');
      const center = document.querySelector('[data-testid="center-workspace"]');
      if (!topBar || desktopSidebar || !center) return false;
      const tbRect = topBar.getBoundingClientRect();
      const cwRect = center.getBoundingClientRect();
      return tbRect.width > 0 && tbRect.height > 0 && cwRect.width > 300 && cwRect.left >= 0 && cwRect.right <= 395;
    }
  );
  const mobileMetrics = await evalJs(
    cdp,
    `(() => {
      const tb = document.querySelector('[data-testid="mobile-top-bar"]').getBoundingClientRect();
      const cw = document.querySelector('[data-testid="center-workspace"]').getBoundingClientRect();
      return {
        innerWidth: window.innerWidth,
        topBar: { w: Math.round(tb.width), h: Math.round(tb.height) },
        center: { l: Math.round(cw.left), r: Math.round(cw.right), w: Math.round(cw.width), h: Math.round(cw.height) },
      };
    })()`
  );
  if (!(mobileMetrics.center.w > 300 && mobileMetrics.center.l >= 0 && mobileMetrics.center.r <= 395)) {
    throw new Error(`Mobile center-workspace clipped or negative width: ${JSON.stringify(mobileMetrics)}`);
  }

  // Resize back to desktop 1280x800 and verify 3-column layout restores cleanly.
  await cdp.send("Emulation.setDeviceMetricsOverride", {
    width: 1280,
    height: 800,
    deviceScaleFactor: 2,
    mobile: false,
  });
  await waitForCondition(
    cdp,
    "Studio Workspace restored 3-column desktop layout after resize back to 1280x800",
    () =>
      Boolean(document.querySelector('[data-testid="desktop-sidebar"]')) &&
      !document.querySelector('[data-testid="mobile-top-bar"]')
  );
  console.log(
    `    PASS Mobile Portrait Resize (393x852 mobile-top-bar=${mobileMetrics.topBar.w}x${mobileMetrics.topBar.h}, center=${mobileMetrics.center.w}x${mobileMetrics.center.h}, restored desktop)`
  );
}
