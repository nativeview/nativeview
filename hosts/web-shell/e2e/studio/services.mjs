/**
 * Section 8g: Host Services (`NV_IFACE_HOST = 5`) Browser E2E, forced-colors,
 * Linking, Clipboard, Host Conformance, and Canvas Live DPR; plus
 * Section 7e: No-store `WebBackend::set_inspector_flags` & deliberate WASM panic probe.
 */

import fs from "node:fs";
import path from "node:path";
import { evalJs } from "../cdp.mjs";
import { runCanvasLiveDprSuite } from "../graphics/canvas_dpr.mjs";
import { runCanvasParitySuite } from "../graphics/canvas_parity.mjs";
import { runChartsParitySuite } from "../graphics/charts_parity.mjs";
import { runClipboardWebSuite } from "../platform/clipboard.mjs";
import { runHostConformanceWebSuite, runPackConformanceWebSuite } from "../conformance.mjs";
import { runFilesystemWebSuite } from "../platform/filesystem.mjs";
import { runLinkingWebSuite } from "../platform/linking.mjs";
import { runNativeComponentWebSuite } from "../platform/native_component.mjs";
import { runGesturesWebSuite } from "../platform/gestures.mjs";
import { runTvLiveProbesSuite } from "../platform/tv_probes.mjs";
import { REPO_ROOT, WEB_SHELL_DIR, clickElement, lineOf, pressKey, waitForCondition } from "../helpers.mjs";

export async function runHostServicesSuite({ cdp, baseUrl }) {
  // 8g. Host Services (`NV_IFACE_HOST = 5`) Browser E2E:
  //     - 5 mount/unmount cycles assert 0 leaked Rust & JS closure/listener slab entries
  //     - Live `prefers-color-scheme` dark <-> light transition flushes via `wasm_drain` microtask
  //     - Live DPR change re-arms `(resolution: <dpr>dppx)` watcher
  //     - Live `languagechange` pushes `EVENT_LOCALE_CHANGED` and re-renders Studio with `de-DE`
  await cdp.send("Emulation.setDeviceMetricsOverride", {
    width: 1280,
    height: 800,
    deviceScaleFactor: 1,
    mobile: false,
  });
  await cdp.send("Emulation.setEmulatedMedia", {
    features: [{ name: "prefers-color-scheme", value: "dark" }],
  });
  await cdp.send("Page.navigate", { url: `${baseUrl}/?app=studio&ws=off&bundle=dev` });
  await waitForCondition(
    cdp,
    "dev bundle mounted Studio in Dark mode with host_services_slab_counts probe",
    () =>
      window.__nvBundle === "dev" &&
      typeof window.__nvWasmMod?.host_services_slab_counts === "function" &&
      (document.getElementById("app")?.innerText || "").includes("Dark |")
  );

  // Capture baseline slab counts with 1 mounted primary surface, then mount/unmount a secondary
  // Studio surface 5 times and verify every Rust + JS closure/listener count returns to baseline.
  const baselineSlabs = await evalJs(
    cdp,
    `Array.from(window.__nvWasmMod.host_services_slab_counts())`
  );
  const cycleResult = await evalJs(
    cdp,
    `(() => {
      const mod = window.__nvWasmMod;
      let el = document.getElementById('nv-host-cycle-mount');
      if (!el) {
        el = document.createElement('div');
        el.id = 'nv-host-cycle-mount';
        el.style.cssText = 'position:fixed;left:-9999px;top:0;width:800px;height:600px;';
        document.body.appendChild(el);
      }
      const beforeShells = mod.active_shell_count();
      for (let i = 0; i < 5; i++) {
        const ctrl = mod.start_studio_workspace_app_on_surface(90 + i, 'nv-host-cycle-mount', null);
        ctrl.unmount();
        ctrl.free();
      }
      el.remove();
      const afterShells = mod.active_shell_count();
      const afterSlabs = Array.from(mod.host_services_slab_counts());
      return { beforeShells, afterShells, afterSlabs };
    })()`
  );
  if (
    cycleResult.afterShells !== cycleResult.beforeShells ||
    JSON.stringify(cycleResult.afterSlabs) !== JSON.stringify(baselineSlabs)
  ) {
    throw new Error(
      `Host services closure/listener leak after 5 mount/unmount cycles: baseline=${JSON.stringify(
        baselineSlabs
      )}, got=${JSON.stringify(cycleResult)}`
    );
  }
  console.log(
    `    PASS Host Services 5x mount/unmount closure/listener cleanup (baseline=${JSON.stringify(
      baselineSlabs
    )}, after=${JSON.stringify(cycleResult.afterSlabs)})`
  );

  // Remounting on an existing surface_id while JS still holds ctrl1 (before ctrl1.free()) MUST
  // leave every host-service count at baseline once both controllers are gone.
  const remountResult = await evalJs(
    cdp,
    `(() => {
      const mod = window.__nvWasmMod;
      const el = document.createElement('div');
      el.id = 'nv-host-remount-test';
      el.style.cssText = 'position:fixed;left:-9999px;top:0;width:640px;height:480px;';
      document.body.appendChild(el);
      const ctrl1 = mod.start_studio_workspace_app_on_surface(95, 'nv-host-remount-test', null);
      const afterFirst = Array.from(mod.host_services_slab_counts());
      // Replace surface 95 BEFORE ctrl1.free()!
      const ctrl2 = mod.start_studio_workspace_app_on_surface(95, 'nv-host-remount-test', null);
      const afterReplace = Array.from(mod.host_services_slab_counts());
      ctrl2.unmount();
      ctrl2.free();
      ctrl1.free();
      el.remove();
      const afterAll = Array.from(mod.host_services_slab_counts());
      return { afterFirst, afterReplace, afterAll };
    })()`
  );
  if (JSON.stringify(remountResult.afterAll) !== JSON.stringify(baselineSlabs)) {
    throw new Error(
      `Remount on same surface_id leaked DOM listeners before ctrl1.free(): baseline=${JSON.stringify(
        baselineSlabs
      )}, got=${JSON.stringify(remountResult)}`
    );
  }
  console.log("    PASS Host Services same-surface remount cleanup");

  // Live prefers-color-scheme Dark -> Light transition via CDP Emulation.setEmulatedMedia.
  await cdp.send("Emulation.setEmulatedMedia", {
    features: [{ name: "prefers-color-scheme", value: "light" }],
  });
  await waitForCondition(
    cdp,
    "Studio re-rendered to Light mode via wasm_drain microtask on prefers-color-scheme change",
    () => (document.getElementById("app")?.innerText || "").includes("Light |")
  );
  await cdp.send("Emulation.setEmulatedMedia", {
    features: [{ name: "prefers-color-scheme", value: "dark" }],
  });
  await waitForCondition(
    cdp,
    "Studio re-rendered back to Dark mode via wasm_drain microtask",
    () => (document.getElementById("app")?.innerText || "").includes("Dark |")
  );

  // Live DPR re-arming in the one system-env web host shared by two mounted surfaces (1 and 97).
  const dprMqlResult = await evalJs(
    cdp,
    `(async () => {
      const mod = window.__nvWasmMod;
      const tick = () => new Promise((r) => setTimeout(r, 0));
      const delivered = (s) => Array.from(mod.host_services_delivered_theme(s));
      const dprQueries = () => captured.filter((c) => c.query.includes('dppx'));
      const origMatchMedia = window.matchMedia.bind(window);
      const origDprDesc = Object.getOwnPropertyDescriptor(window, 'devicePixelRatio');
      const captured = [];
      window.matchMedia = (q) => {
        const mql = origMatchMedia(q);
        if (typeof q === 'string' && q.includes('dppx')) {
          captured.push({ query: q, mql });
        }
        return mql;
      };
      const setDpr = (v) => {
        Object.defineProperty(window, 'devicePixelRatio', {
          configurable: true,
          get: () => v,
        });
      };
      try {
        setDpr(1);
        const el = document.createElement('div');
        el.id = 'nv-host-dpr-mql';
        el.style.cssText = 'position:fixed;left:-9999px;top:0;width:640px;height:480px;';
        document.body.appendChild(el);

        const ctrl = mod.start_studio_workspace_app_on_surface(97, 'nv-host-dpr-mql', null);
        await tick();
        const start1 = delivered(1);
        const start97 = delivered(97);

        // 1x -> 2x: the resize fallback (Blink fires no MQL change for emulated DPR) re-arms.
        setDpr(2);
        window.dispatchEvent(new Event('resize'));
        await tick();
        const q1 = dprQueries().at(-1)?.query || null;
        const mql1 = dprQueries().at(-1)?.mql;
        const at2 = [delivered(1), delivered(97)];

        // 2x -> 3x via MediaQueryListEvent('change') on the re-armed query with ZERO resize.
        setDpr(3);
        mql1.dispatchEvent(new MediaQueryListEvent('change', { matches: false, media: q1 }));
        await tick();
        const q2 = dprQueries().at(-1)?.query || null;
        const mql2 = dprQueries().at(-1)?.mql;
        const at3 = [delivered(1), delivered(97)];

        // The stale 2dppx query must already be detached by the re-arm.
        mql1.dispatchEvent(new MediaQueryListEvent('change', { matches: false, media: q1 }));
        await tick();
        const afterStale = [delivered(1), delivered(97)];

        ctrl.unmount();
        ctrl.free();
        el.remove();

        // Surface 1 still receives through the shared host; surface 97 has no host any more.
        setDpr(1);
        mql2.dispatchEvent(new MediaQueryListEvent('change', { matches: false, media: q2 }));
        await tick();
        const afterUnmount = [delivered(1), delivered(97)];
        const afterSlabs = Array.from(mod.host_services_slab_counts());
        return { start1, start97, q1, at2, q2, at3, afterStale, afterUnmount, afterSlabs };
      } finally {
        window.matchMedia = origMatchMedia;
        if (origDprDesc) {
          Object.defineProperty(window, 'devicePixelRatio', origDprDesc);
        } else {
          delete window.devicePixelRatio;
        }
      }
    })()`
  );
  {
    const r = dprMqlResult;
    const n1 = r.start1[0];
    const n97 = r.start97[0];
    const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
    const ok =
      r.start97.length === 3 &&
      r.q1 === "(resolution: 2dppx)" &&
      same(r.at2, [[n1 + 1, 200, 0], [n97 + 1, 200, 0]]) &&
      r.q2 === "(resolution: 3dppx)" &&
      same(r.at3, [[n1 + 2, 300, 0], [n97 + 2, 300, 0]]) &&
      same(r.afterStale, r.at3) &&
      same(r.afterUnmount, [[n1 + 3, 100, 0], []]) &&
      same(r.afterSlabs, baselineSlabs);
    if (!ok) {
      throw new Error(
        `DPR re-arming / stale-listener detachment / two-surface fan-out failed: baseline=${JSON.stringify(
          baselineSlabs
        )}, got=${JSON.stringify(r)}`
      );
    }
  }

  // Also verify real CDP Emulation.setDeviceMetricsOverride exercises the live `resize` DPR fallback on surface 1.
  await waitForCondition(
    cdp,
    "surface 1 was last delivered scale_factor_x100 100 on 1x DPR",
    () => window.__nvWasmMod.host_services_delivered_theme(1)[1] === 100
  );
  await cdp.send("Emulation.setDeviceMetricsOverride", {
    width: 1280,
    height: 801,
    deviceScaleFactor: 2,
    mobile: false,
  });
  await waitForCondition(
    cdp,
    "surface 1 delivered scale_factor_x100 200 on CDP DPR change (1x -> 2x)",
    () => window.__nvWasmMod.host_services_delivered_theme(1)[1] === 200
  );
  await cdp.send("Emulation.clearDeviceMetricsOverride");

  // Live languagechange dispatches EVENT_LOCALE_CHANGED and updates Studio DOM to de-DE.
  await evalJs(
    cdp,
    `(() => {
      Object.defineProperty(navigator, 'language', { value: 'de-DE', configurable: true });
      window.dispatchEvent(new Event('languagechange'));
      return navigator.language;
    })()`
  );
  await waitForCondition(
    cdp,
    "Studio re-rendered with de-DE locale via EVENT_LOCALE_CHANGED push",
    () => (document.getElementById("app")?.innerText || "").includes("Dark | de-DE")
  );
  console.log(
    "    PASS Host Services live prefers-color-scheme, DPR re-arm, and languagechange E2E via wasm_drain"
  );

  // 7d-ii. Live `(forced-colors: active)` alone -> delivered ContrastLevel::High + live
  //        Studio Metrics `<canvas>` 1.5x -> 2.0x DPR rescale & zero-leak watcher unmount.
  await cdp.send("Emulation.setEmulatedMedia", { features: [] });
  await waitForCondition(
    cdp,
    "surface 1 delivered contrast Standard when forced-colors is inactive",
    () => window.__nvWasmMod.host_services_delivered_theme(1)[2] === 0
  );
  await cdp.send("Emulation.setEmulatedMedia", {
    features: [{ name: "forced-colors", value: "active" }],
  });
  try {
    await waitForCondition(
      cdp,
      "surface 1 delivered contrast High on forced-colors:active alone (no prefers-contrast)",
      () => window.__nvWasmMod.host_services_delivered_theme(1)[2] === 1
    );
    console.log("    PASS (forced-colors: active) alone -> ContrastLevel::High delivered via live matchMedia");
  } finally {
    await cdp.send("Emulation.setEmulatedMedia", { features: [] });
  }
  await waitForCondition(
    cdp,
    "surface 1 delivered contrast Standard after clearing forced-colors",
    () => window.__nvWasmMod.host_services_delivered_theme(1)[2] === 0
  );

  await runLinkingWebSuite({ cdp, evalJs, waitForCondition });
  await runClipboardWebSuite({ cdp, evalJs, waitForCondition });
  await runHostConformanceWebSuite({ cdp, evalJs });
  await runPackConformanceWebSuite({ cdp, evalJs });
  await runTvLiveProbesSuite({ cdp, evalJs, pressKey });
  await runGesturesWebSuite({ cdp, evalJs });
  await runNativeComponentWebSuite({ cdp, evalJs });
  await runCanvasParitySuite({ cdp, evalJs });
  await runChartsParitySuite({ cdp, evalJs });

  const slice1cQaDir = process.env.NV_KS_QA_DIR || "";
  const captureSlice1cPng = async (client, dir, name) => {
    if (!dir) return;
    fs.mkdirSync(dir, { recursive: true });
    await new Promise((r) => setTimeout(r, 120));
    const { data } = await client.send("Page.captureScreenshot", { format: "png" });
    fs.writeFileSync(path.join(dir, `${name}.png`), Buffer.from(data, "base64"));
  };
  await runCanvasLiveDprSuite({
    cdp,
    evalJs,
    waitForCondition,
    clickElement,
    capturePng: captureSlice1cPng,
    qaDir: slice1cQaDir,
  });
  // Last: it reloads the page.
  await runFilesystemWebSuite({ cdp, evalJs, waitForCondition, clickElement });
}

export async function runInspectorAndPanicProbe({ cdp, baseUrl, consoleLogs, devBuild }) {
  // 7e. P1-A: Verify no-store `WebBackend::set_inspector_flags` emits live SC badges instead of
  //     breaking early on `NodeId::ROOT`, before running the deliberate panic probe on `bundle=dev`.
  await cdp.send("Page.navigate", { url: `${baseUrl}/?app=studio&ws=off&bundle=dev` });
  await waitForCondition(
    cdp,
    "dev bundle remounted for no-store inspector & deliberate panic probes",
    () =>
      window.__nvBundle === "dev" &&
      typeof window.__nvWasmMod?.panic_probe === "function" &&
      typeof window.__nvWasmMod?.start_kitchen_sink_app_on_surface === "function"
  );
  const noStoreSc = await evalJs(
    cdp,
    `(() => {
      const el = document.createElement('div');
      el.id = 'nv-nostore-insp-probe';
      el.style.cssText = 'position:fixed;inset:0;width:1280px;height:840px;z-index:1000;background:#0f172a;';
      document.body.appendChild(el);
      const ctrl = window.__nvWasmMod.start_kitchen_sink_app_on_surface(98, 'nv-nostore-insp-probe', null);
      try {
        const flags = ctrl.debug_set_inspector_flags_no_store(0x1f);
        const host = document.querySelector('body > [data-nv-inspector-host]');
        const activeSc = host?.shadowRoot?.querySelectorAll('[data-role="sc-layer"] [data-active="1"]').length ?? 0;
        ctrl.unmount();
        const hostAfterUnmount = Boolean(document.querySelector('[data-nv-inspector-host]'));
        return { flags, activeSc, hostAfterUnmount };
      } finally {
        ctrl.free();
        el.remove();
      }
    })()`
  );
  if (noStoreSc.flags !== 0x1f || noStoreSc.activeSc < 1 || noStoreSc.hostAfterUnmount) {
    throw new Error(`No-store set_inspector_flags SC badge probe (P1-A) failed: ${JSON.stringify(noStoreSc)}`);
  }
  console.log(`    PASS No-store WebBackend::set_inspector_flags emitted ${noStoreSc.activeSc} SC badge(s) without breaking on NodeId::ROOT`);
  const panicLine = lineOf(path.join(REPO_ROOT, "packages/tools/web-probes/src/semantic_style.rs"), 'panic!("{message}")');
  const logsBefore = consoleLogs.length;
  const panicOutcome = await evalJs(
    cdp,
    `(() => { try { window.__nvWasmMod.panic_probe('nv-e2e-panic-probe'); return 'returned'; } catch (e) { return String(e); } })()`
  );
  const panicLogs = consoleLogs.slice(logsBefore).filter((l) => l.includes("[NV Web Panic]"));
  const location = `packages/tools/web-probes/src/semantic_style.rs:${panicLine}:`;
  if (
    panicLogs.length !== 1 ||
    !panicLogs[0].includes("nv-e2e-panic-probe") ||
    !panicLogs[0].includes(location) ||
    !/RuntimeError|unreachable/.test(panicOutcome)
  ) {
    throw new Error(
      `Panic probe: expected one "[NV Web Panic]" log with the message and ${location}, then a trap; got ${JSON.stringify({ panicLogs, panicOutcome })}`
    );
  }
  console.log(`    PASS Rust panic message + location in the console (${location}) in the ${devBuild ? "debug" : "release"} dev bundle`);
}
