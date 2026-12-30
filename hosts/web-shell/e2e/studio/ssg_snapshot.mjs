/**
 * Suite [8/8]: Generic Web SSG (Cold Visit) + 0ms Instant Snapshot & State Restore (Returning Visit).
 */

import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { evalJs, startStaticServer } from "../cdp.mjs";
import {
  REPO_ROOT,
  WEB_SHELL_DIR,
  clickElement,
  findByTestId,
  pressKey,
  typeIntoInput,
  waitForCondition,
} from "../helpers.mjs";

// Wait for the actual module request, so identity and replay are checked on the new document.
async function beforeWasm(cdp, url, inspect) {
  await cdp.send("Fetch.enable", { patterns: [{ urlPattern: "*.wasm", requestStage: "Request" }] });
  const pausedIds = [];
  const off = cdp.on("Fetch.requestPaused", ({ requestId }) => pausedIds.push(requestId));
  const first = cdp.waitForEvent("Fetch.requestPaused");
  try {
    await cdp.send("Page.navigate", { url });
    await first.promise;
    await inspect();
    for (const requestId of pausedIds.splice(0)) {
      await cdp.send("Fetch.continueRequest", { requestId }).catch(() => {});
    }
  } finally {
    off();
    first.cancel();
    await cdp.send("Fetch.disable");
  }
}

export async function runSsgSnapshotSuite({ cdp, setAllowExpectedOfflineWasmError }) {
  console.log("==> [8/8] Testing Cold SSG + 0ms Instant Snapshot & State Restore (.wasm blocked & unblocked, hydration, replay, ?reset=1)...");
  await cdp.send("Network.enable");

  // Serve static first frames and the real per-app bundles on a fresh origin.
  const ssgTmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "nv-web-ssg-e2e-"));
  let server;
  try {
    const build = spawnSync("cargo", ["test", "--locked", "-p", "nativeview-web-shell", "--test", "ssg"], {
      cwd: REPO_ROOT, env: { ...process.env, NV_WEB_SSG_DIR: ssgTmpDir }, stdio: "inherit",
    });
    if (build.error) throw build.error;
    if (build.status !== 0) throw new Error(`Web shell SSG failed (exit=${build.status})`);
    for (const dir of ["pkg", "assets"]) {
      fs.symlinkSync(path.join(WEB_SHELL_DIR, dir), path.join(ssgTmpDir, dir), "junction");
    }
    fs.copyFileSync(path.join(WEB_SHELL_DIR, "apps.json"), path.join(ssgTmpDir, "apps.json"));
    const staged = await startStaticServer(ssgTmpDir);
    server = staged.server;
    const url = slug => `http://127.0.0.1:${staged.port}/${slug}.html?app=${slug}&ws=off`;
    const studioSsgUrl = url("studio");
    const kitchenSinkSsgUrl = url("kitchen-sink");

    // 8a. COLD FIRST VISIT (empty localStorage, .wasm COMPLETELY BLOCKED) -> full initial
    //     Studio AND Kitchen Sink UIs must ALREADY be visibly rendered at 0ms from embedded SSG HTML+CSS!
    setAllowExpectedOfflineWasmError(true);
    await cdp.send("Network.setBlockedURLs", { urls: ["*.wasm"] });
    try {
      await cdp.send("Page.navigate", { url: studioSsgUrl });
      await waitForCondition(
        cdp,
        "Cold first-visit Studio SSG rendered full initial UI at 0ms with empty localStorage and .wasm blocked",
        () => {
          const app = document.getElementById("app");
          const status = document.getElementById("nv-status");
          const text = app?.innerText || "";
          return (
            localStorage.length === 0 &&
            app?.dataset.nvRestored === undefined &&
            window.__nvWasmMod === undefined &&
            window.__nvController === undefined &&
            Boolean(document.querySelector("style[data-nv-base]")) &&
            Boolean(document.querySelector("style[data-nv-ssr][data-nv-hashes]")) &&
            Boolean(app?.querySelector("[data-nv-ssr-hash]")) &&
            typeof document.__nvHost?.replay?.app === "function" &&
            text.includes("AETHER") &&
            text.includes("Issue Board") &&
            text.includes("AET-101") &&
            text.includes("Done (1)") &&
            status?.textContent === "Snapshot (offline)"
          );
        }
      );

      await cdp.send("Page.navigate", { url: kitchenSinkSsgUrl });
      await waitForCondition(
        cdp,
        "Cold first-visit Kitchen Sink SSG rendered full initial UI at 0ms with empty localStorage and .wasm blocked",
        () => {
          const app = document.getElementById("app");
          const status = document.getElementById("nv-status");
          const text = app?.innerText || "";
          return (
            localStorage.length === 0 &&
            app?.dataset.nvRestored === undefined &&
            window.__nvWasmMod === undefined &&
            window.__nvController === undefined &&
            Boolean(document.querySelector("style[data-nv-base]")) &&
            Boolean(document.querySelector("style[data-nv-ssr][data-nv-hashes]")) &&
            Boolean(app?.querySelector("[data-nv-ssr-hash]")) &&
            typeof document.__nvHost?.replay?.app === "function" &&
            text.includes("NV Kitchen Sink") &&
            text.includes("Count: 0") &&
            text.includes("Increment +") &&
            status?.textContent === "Snapshot (offline)"
          );
        }
      );
      console.log("    PASS Cold First-Visit SSG with .wasm COMPLETELY BLOCKED (Studio + Kitchen Sink painted at 0ms with empty localStorage)");
    } finally {
      await cdp.send("Network.setBlockedURLs", { urls: [] });
      setAllowExpectedOfflineWasmError(false);
    }

    // 8b. COLD FIRST-VISIT ZERO-MISMATCH HYDRATION (.wasm unblocked, empty localStorage) for BOTH Studio & Kitchen Sink!
    const verifyColdSsgHydration = async (url, label, expectedAppName, minAdopted) => {
      await beforeWasm(cdp, url, async () => {
        await waitForCondition(
          cdp,
          `${label} cold SSG DOM present before .wasm resolves`,
          () =>
            localStorage.length === 0 &&
            Boolean(document.querySelector('#app [data-nv-id="1"][data-nv-ssr-hash]')) &&
            window.__nvController === undefined
        );
        await evalJs(
          cdp,
          `(() => { window.__nvColdSsgRootBefore = document.querySelector('#app [data-nv-id="1"]'); return Boolean(window.__nvColdSsgRootBefore); })()`
        );
      });
      await waitForCondition(
        cdp,
        `${label} cold SSG hydrated with 0 mismatches`,
        `() => window.__nvController?.app_name === ${JSON.stringify(expectedAppName)} && window.__nvController?.is_hydrated() === true`
      );
      const stats = await evalJs(
        cdp,
        `(() => {
          const ctrl = window.__nvController;
          return {
            hydrated: ctrl.is_hydrated(),
            restored: ctrl.restored_from_snapshot(),
            mismatches: Number(ctrl.hydration_mismatch_count()),
            mismatchDetails: ctrl.hydration_mismatch_details(),
            mismatchNodes: [...new Set(ctrl.hydration_mismatch_details().split(' ').filter(Boolean).map((m) => m.split(':')[0]))]
              .map((id) => {
                const el = document.querySelector('#app [data-nv-id="' + id + '"]');
                if (!el) return id + ':gone';
                const path = [];
                for (let a = el; a && path.length < 6; a = a.parentElement) {
                  const t = a.getAttribute('data-testid');
                  if (t) path.push(t);
                }
                const kids = [...el.children].map((c) => c.getAttribute('data-testid') || c.tagName.toLowerCase());
                return id + ':' + path.join('<') + ' kids=' + kids.join(',') + ' text=' + (el.textContent || '').slice(0, 80);
              }),
            replaced: Number(ctrl.hydration_replaced_count()),
            adopted: Number(ctrl.hydration_adopted_count()),
            rootIdentityPreserved: window.__nvColdSsgRootBefore === document.querySelector('#app [data-nv-id="1"]'),
          };
        })()`
      );
      if (
        !stats.hydrated ||
        stats.restored !== false ||
        stats.mismatches !== 0 ||
        stats.replaced !== 0 ||
        !(stats.adopted >= minAdopted) ||
        !stats.rootIdentityPreserved
      ) {
        throw new Error(`${label} cold SSG hydration failed: ${JSON.stringify(stats)}`);
      }
      return stats;
    };

    const coldKitchenSinkStats = await verifyColdSsgHydration(kitchenSinkSsgUrl, "Kitchen Sink", "KitchenSinkApp", 20);
    await evalJs(cdp, `window.__nvController?.clear_snapshot(); localStorage.clear(); true`);
    const coldStudioStats = await verifyColdSsgHydration(studioSsgUrl, "Studio", "StudioWorkspaceApp", 20);
    console.log(
      `    PASS Cold First-Visit SSG Hydration (Studio adopted=${coldStudioStats.adopted} mismatches=0 rootId=true; Kitchen Sink adopted=${coldKitchenSinkStats.adopted} mismatches=0 rootId=true)`
    );

    // 8c. RETURNING USER VISIT: Mutate Studio on the SSG page, persist NV_WEB_SNAPSHOT + WorkspaceState,
    //     then block .wasm and assert <script data-nv-snapshot-boot> overrides default Board SSG with mutated Docs at 0ms!
    await typeIntoInput(
      cdp,
      `document.querySelector('[data-testid="board-new-task-input"]')`,
      "Zero-MS Snapshot Task",
      "snapshot board-new-task-input"
    );
    await pressKey(cdp, { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
    await waitForCondition(
      cdp,
      "Mutated Studio added AET-105 Zero-MS Snapshot Task",
      () => (document.getElementById("app")?.innerText || "").includes("Zero-MS Snapshot Task")
    );
    await clickElement(cdp, `document.querySelector('[data-testid="task-status-1"]')`, "snapshot task-status-1");
    await waitForCondition(
      cdp,
      "Mutated Studio advanced AET-101 to Done (2)",
      () => (document.getElementById("app")?.innerText || "").includes("Done (2)")
    );
    await clickElement(cdp, `document.querySelector('[data-testid="nav-docs"]')`, "snapshot nav-docs");
    await waitForCondition(
      cdp,
      "Mutated Studio switched to Docs view",
      () => (document.getElementById("app")?.innerText || "").includes("RFC-042: Zero-Copy NvSceneView")
    );
    await waitForCondition(
      cdp,
      "Studio NV_WEB_SNAPSHOT frame snapshot and NV_WEB_STATE WorkspaceState persisted automatically to localStorage",
      () => {
        const version = document.getElementById("app").dataset.nvSchema;
        const snap = localStorage.getItem(`nv:snap:studio:v${version}`) || "";
        const state = localStorage.getItem(`nv:state:studio:v${version}`) || "";
        return (
          snap.startsWith(`NV_WEB_SNAPSHOT|${version}|`) &&
          snap.includes("RFC-042: Zero-Copy NvSceneView") &&
          snap.includes("doc-tab-2") &&
          state.startsWith(`NV_WEB_STATE|${version}|`)
        );
      }
    );

    // BLOCK ALL `.wasm` requests and reload Studio SSG page -> returning user's mutated Docs view MUST override default Board SSG at 0ms!
    setAllowExpectedOfflineWasmError(true);
    await cdp.send("Network.setBlockedURLs", { urls: ["*.wasm"] });
    try {
      await cdp.send("Page.navigate", { url: studioSsgUrl });
      await waitForCondition(
        cdp,
        "Returning-user 0ms snapshot overrode default Board SSG with mutated Docs view while .wasm was blocked",
        () => {
          const app = document.getElementById("app");
          const status = document.getElementById("nv-status");
          const text = app?.innerText || "";
          return (
            app?.dataset.nvRestored === "1" &&
            window.__nvWasmMod === undefined &&
            window.__nvController === undefined &&
            Boolean(document.querySelector("style[data-nv-base]")) &&
            Boolean(document.querySelector("style[data-nv-ssr][data-nv-hashes]")) &&
            typeof document.__nvHost?.replay?.app === "function" &&
            text.includes("AETHER") &&
            text.includes("RFC-042: Zero-Copy NvSceneView") &&
            !text.includes("Issue Board") &&
            status?.textContent === "Snapshot (offline)"
          );
        }
      );
      console.log("    PASS Returning-User 0ms Snapshot Override with .wasm COMPLETELY BLOCKED (mutated Docs overrode cold Board SSG)");
    } finally {
      await cdp.send("Network.setBlockedURLs", { urls: [] });
      setAllowExpectedOfflineWasmError(false);
    }

    // 8d. Returning-User Hydration + Pre-Hydration Click Replay (pause .wasm mid-flight, click doc-tab-2, release .wasm).
    await beforeWasm(cdp, studioSsgUrl, async () => {
      await waitForCondition(
        cdp,
        "0ms snapshot painted while .wasm request is paused mid-flight",
        () =>
          document.getElementById("app")?.dataset.nvRestored === "1" &&
          Boolean(document.querySelector('[data-testid="doc-tab-2"]')) &&
          window.__nvController === undefined
      );
      await evalJs(
        cdp,
        `(() => {
          window.__nvSnapRootBefore = document.querySelector('#app [data-nv-id="1"]');
          return Boolean(window.__nvSnapRootBefore);
        })()`
      );
      await clickElement(cdp, `document.querySelector('[data-testid="doc-tab-2"]')`, "pre-hydration doc-tab-2");
    });

    await waitForCondition(
      cdp,
      "WASM hydrated restored mutated Studio snapshot and replayed pre-hydration doc-tab-2 click",
      () => {
        const ctrl = window.__nvController;
        const text = document.getElementById("app")?.innerText || "";
        return (
          Boolean(ctrl) &&
          ctrl.restored_from_snapshot() === true &&
          ctrl.is_hydrated() === true &&
          text.includes("Pre-Flight Gates")
        );
      }
    );

    const snapHydrateStats = await evalJs(
      cdp,
      `(() => {
        const ctrl = window.__nvController;
        const app = document.getElementById("app");
        const rootAfter = document.querySelector('#app [data-nv-id="1"]');
        const savedChunks = JSON.parse(localStorage.getItem('nv:chunks:studio:v' + app.dataset.nvSchema) || '[]');
        const initialChunks = Array.isArray(document.__nvHost?._initialChunks) ? document.__nvHost._initialChunks : [];
        return {
          restored: ctrl.restored_from_snapshot(),
          hydrated: ctrl.is_hydrated(),
          mismatches: Number(ctrl.hydration_mismatch_count()),
          replaced: Number(ctrl.hydration_replaced_count()),
          adopted: Number(ctrl.hydration_adopted_count()),
          replayed: Number(ctrl.hydration_replayed_events()),
          rootIdentityPreserved: window.__nvSnapRootBefore === rootAfter,
          savedChunks,
          initialChunks,
        };
      })()`
    );
    if (
      !snapHydrateStats.restored ||
      !snapHydrateStats.hydrated ||
      snapHydrateStats.mismatches !== 0 ||
      snapHydrateStats.replaced !== 0 ||
      !(snapHydrateStats.adopted > 20) ||
      !(snapHydrateStats.replayed >= 1) ||
      !snapHydrateStats.rootIdentityPreserved ||
      !snapHydrateStats.savedChunks.includes("studio_docs") ||
      !snapHydrateStats.initialChunks.includes("studio_docs")
    ) {
      throw new Error(`Snapshot hydration invariant failed: ${JSON.stringify(snapHydrateStats)}`);
    }

    await clickElement(cdp, `document.querySelector('[data-testid="nav-board"]')`, "restored nav-board");
    await waitForCondition(
      cdp,
      "Restored Studio WorkspaceState preserved Board task AET-105 and Done (2)",
      () => {
        const text = document.getElementById("app")?.innerText || "";
        return text.includes("Zero-MS Snapshot Task") && text.includes("Done (2)");
      }
    );
    console.log(
      `    PASS Returning-User Studio Hydration + Replay (adopted=${snapHydrateStats.adopted}, mismatches=0, replayed=${snapHydrateStats.replayed}, rootIdentity=true, WorkspaceState Board intact)`
    );

    // 8e. Kitchen Sink Returning-User 0ms Snapshot + Binary State Restore + Zero-Mismatch Hydration.
    await cdp.send("Page.navigate", { url: `${kitchenSinkSsgUrl}&reset=1` });
    await waitForCondition(
      cdp,
      "Kitchen Sink SSG reset to Count: 0 with 0-mismatch cold SSG hydration",
      () =>
        window.__nvController?.app_name === "KitchenSinkApp" &&
        window.__nvController?.is_hydrated() === true &&
        Number(window.__nvController?.hydration_mismatch_count()) === 0 &&
        (document.getElementById("app")?.innerText || "").includes("Count: 0")
    );
    await cdp.send("Page.navigate", { url: kitchenSinkSsgUrl });
    await waitForCondition(
      cdp,
      "Kitchen Sink SSG mounted for mutation",
      () =>
        window.__nvController?.app_name === "KitchenSinkApp" &&
        (document.getElementById("app")?.innerText || "").includes("Count: 0")
    );
    for (let i = 1; i <= 3; i++) {
      await clickElement(cdp, findByTestId("ks-counter-inc"), `Snapshot Kitchen Sink Increment #${i}`);
      await waitForCondition(
        cdp,
        `Kitchen Sink incremented to Count: ${i}`,
        `() => (document.getElementById("app")?.innerText || "").includes("Count: ${i}")`
      );
    }
    await waitForCondition(
      cdp,
      "Kitchen Sink snapshot + binary state persisted to localStorage",
      () => {
        const version = document.getElementById("app").dataset.nvSchema;
        return (
          localStorage.getItem(`nv:snap:kitchen-sink:v${version}`)?.startsWith(`NV_WEB_SNAPSHOT|${version}|`) &&
          localStorage.getItem(`nv:state:kitchen-sink:v${version}`)?.startsWith(`NV_WEB_STATE|${version}|`)
        );
      }
    );

    // Verify returning-user 0ms instant restore even with .wasm BLOCKED!
    setAllowExpectedOfflineWasmError(true);
    await cdp.send("Network.setBlockedURLs", { urls: ["*.wasm"] });
    try {
      await cdp.send("Page.navigate", { url: kitchenSinkSsgUrl });
      await waitForCondition(
        cdp,
        "Kitchen Sink returning-user 0ms instant snapshot painted Count: 3 with .wasm blocked",
        () => {
          const app = document.getElementById("app");
          const status = document.getElementById("nv-status");
          return (
            app?.dataset.nvRestored === "1" &&
            window.__nvWasmMod === undefined &&
            (app?.innerText || "").includes("Count: 3") &&
            status?.textContent === "Snapshot (offline)"
          );
        }
      );
    } finally {
      await cdp.send("Network.setBlockedURLs", { urls: [] });
      setAllowExpectedOfflineWasmError(false);
    }

    await cdp.send("Page.navigate", { url: kitchenSinkSsgUrl });
    await waitForCondition(
      cdp,
      "Kitchen Sink hydrated restored Count: 3 snapshot with 0 mismatches",
      () => {
        const ctrl = window.__nvController;
        return (
          Boolean(ctrl) &&
          ctrl.app_name === "KitchenSinkApp" &&
          ctrl.restored_from_snapshot() === true &&
          ctrl.is_hydrated() === true &&
          Number(ctrl.hydration_mismatch_count()) === 0 &&
          Number(ctrl.hydration_replaced_count()) === 0 &&
          Number(ctrl.hydration_adopted_count()) >= 20 &&
          (document.getElementById("app")?.innerText || "").includes("Count: 3")
        );
      }
    );
    console.log("    PASS Kitchen Sink 0ms Instant Snapshot + Binary State Restore (Count: 3, mismatches=0)");

    // 8f. `?reset=1` clears localStorage, preserves clean build-time SSG Board HTML with 0-mismatch hydration,
    //     and corrupt storage falls back cleanly with zero panics.
    await cdp.send("Page.navigate", { url: `${studioSsgUrl}&reset=1` });
    await waitForCondition(
      cdp,
      "?reset=1 cleared localStorage and hydrated clean build-time SSG Studio Board with 0 mismatches",
      () => {
        const version = document.getElementById("app").dataset.nvSchema;
        const ctrl = window.__nvController;
        const text = document.getElementById("app")?.innerText || "";
        return (
          ctrl?.app_name === "StudioWorkspaceApp" &&
          ctrl?.restored_from_snapshot() === false &&
          ctrl?.is_hydrated() === true &&
          Number(ctrl?.hydration_mismatch_count()) === 0 &&
          Number(ctrl.hydration_replaced_count()) === 0 &&
          localStorage.getItem(`nv:snap:studio:v${version}`) === null &&
          localStorage.getItem(`nv:state:studio:v${version}`) === null &&
          localStorage.getItem(`nv:chunks:studio:v${version}`) === null &&
          text.includes("Issue Board") &&
          text.includes("Done (1)") &&
          !text.includes("Zero-MS Snapshot Task")
        );
      }
    );
    await evalJs(
      cdp,
      `(() => {
        const version = document.getElementById("app").dataset.nvSchema;
        // Finish the old controller's lifecycle save before installing the broken envelopes.
        window.__nvController.unmount();
        localStorage.setItem('nv:snap:studio:v' + version, 'NV_WEB_SNAPSHOT|' + version + '|0000000000000000||0|0|0|15\\n<div data-nv-id="1">corrupt</div>');
        localStorage.setItem('nv:state:studio:v' + version, 'NV_WEB_STATE|' + version + '|!!!CORRUPT!!!');
        return true;
      })()`
    );
    await beforeWasm(cdp, studioSsgUrl, async () => {
      await waitForCondition(cdp, "invalid state reaches boot without replacing the SSG board", () => {
        const app = document.getElementById("app");
        return app?.dataset.nvRestored === undefined && app.innerText.includes("AET-101") &&
          localStorage.getItem(`nv:state:studio:v${app.dataset.nvSchema}`)?.endsWith("!!!CORRUPT!!!");
      });
    });
    await waitForCondition(
      cdp,
      "Corrupt localStorage fell back cleanly to default Studio Board with 0 errors",
      () => {
        const text = document.getElementById("app")?.innerText || "";
        return (
          window.__nvController?.app_name === "StudioWorkspaceApp" &&
          window.__nvController?.restored_from_snapshot() === false &&
          text.includes("Issue Board") &&
          text.includes("AET-101")
        );
      }
    );
    console.log("    PASS ?reset=1 clean clear (0-mismatch cold SSG fallback) + corrupt localStorage automatic recovery");
  } finally {
    server?.closeAllConnections();
    if (server) await new Promise(resolve => server.close(resolve));
    fs.rmSync(ssgTmpDir, { recursive: true, force: true });
  }
}
