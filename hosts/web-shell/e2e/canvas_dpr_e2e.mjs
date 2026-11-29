/**
 * Live Chrome CDP E2E suite: Web `<canvas>` DPR transitions on Studio Metrics `<canvas>`.
 * - Proves backing store (`canvas.width` / `canvas.height`) scales live on BOTH:
 *   (a) pure `matchMedia("(resolution: <dpr>dppx)")` change (`1.5x -> 2.0x -> 2.5x`) with ZERO
 *       `resize` events, asserting `canvas_dpr_watcher_counts()[3]` (`mql_fires`) increments and
 *       stale MQL listeners are detached on re-arm, AND
 *   (b) real CDP `Emulation.setDeviceMetricsOverride` (`1.5x -> 2.0x`).
 * - Proves non-blank vector pixels remain painted after every DPR rescale.
 * - Proves unmounting `<canvas>` (navigating away from Metrics) disarms and cleans up all canvas DPR
 *   watchers (`tracked_canvases === 0 && armed_systems === 0 && js_watchers === 0`) and detaches the
 *   final MQL listener.
 */

export async function runCanvasLiveDprSuite({
  cdp,
  evalJs,
  waitForCondition,
  clickElement,
  capturePng,
  qaDir,
}) {
  console.log("  [Slice 1C] Studio <canvas> Live DPR (matchMedia MQL + CDP 1.5x -> 2.0x) & Zero-Leak Unmount");

  // Start at 1.5x fractional DPR and capture `(resolution: <dpr>dppx)` MediaQueryList instances
  // created when Studio Metrics mounts `<canvas>` so we can test pure MQL transitions without resize.
  await cdp.send("Emulation.setDeviceMetricsOverride", {
    width: 1280,
    height: 840,
    deviceScaleFactor: 1.5,
    mobile: false,
  });

  await evalJs(
    cdp,
    `(() => {
      if (window.__nveCanvasOrigMatchMedia) return;
      const orig = window.matchMedia.bind(window);
      window.__nveCanvasOrigMatchMedia = orig;
      window.__nveCanvasCapturedMqls = [];
      window.matchMedia = (q) => {
        const mql = orig(q);
        // Only the canvas DPR watcher's exact query (other modules may also query dppx).
        if (typeof q === 'string' && /^\\(resolution: [0-9.]+dppx\\)$/.test(q)) {
          window.__nveCanvasCapturedMqls.push({ query: q, mql });
        }
        return mql;
      };
    })()`
  );

  try {
    await clickElement(cdp, `document.querySelector('[data-testid="nav-metrics"]')`, "nav-metrics");
    await waitForCondition(
      cdp,
      "Studio Metrics <canvas> painted at 1.5x DPR",
      () => {
        const c = document.querySelector('canvas[data-testid="metrics-sparkline-canvas"]');
        return Boolean(c && c.width > 0 && c.height > 0);
      }
    );

    const inspectCanvas = async () =>
      evalJs(
        cdp,
        `(() => {
          const c = document.querySelector('canvas[data-testid="metrics-sparkline-canvas"]');
          if (!c) return null;
          const r = c.getBoundingClientRect();
          const ctx = c.getContext('2d');
          const img = ctx.getImageData(0, 0, c.width, c.height).data;
          let nonTransparent = 0;
          const colors = new Set();
          for (let i = 0; i < img.length; i += 4) {
            if (img[i + 3] > 0) {
              nonTransparent++;
              if (colors.size < 32) colors.add((img[i] << 16) | (img[i + 1] << 8) | img[i + 2]);
            }
          }
          const counts = typeof window.__nveWasmMod?.canvas_dpr_watcher_counts === 'function'
            ? Array.from(window.__nveWasmMod.canvas_dpr_watcher_counts())
            : null;
          return {
            dpr: window.devicePixelRatio,
            width: c.width,
            height: c.height,
            cssW: r.width,
            cssH: r.height,
            nonTransparent,
            distinctColors: colors.size,
            counts,
          };
        })()`
      );

    const at15 = await inspectCanvas();
    if (
      !at15 ||
      Math.abs(at15.width - Math.round(at15.cssW * 1.5)) > 4 ||
      !(at15.nonTransparent > 100 && at15.distinctColors >= 2)
    ) {
      throw new Error(`[CanvasDPR] Initial 1.5x canvas paint mismatch: ${JSON.stringify(at15)}`);
    }
    if (!at15.counts || at15.counts[0] < 1 || at15.counts[1] < 1 || at15.counts[2] < 1) {
      throw new Error(`[CanvasDPR] Expected active canvas DPR watcher at 1.5x: ${JSON.stringify(at15.counts)}`);
    }
    if (capturePng && qaDir) {
      await capturePng(cdp, qaDir, "canvas-dpr-1.5x");
    }

    // Part A: Pure `matchMedia("(resolution: <dpr>dppx)")` change WITHOUT any `resize` event!
    // Exercises 1.5x -> 2.0x -> 2.5x re-arming, stale MQL detachment, live backing-store rescale,
    // and non-blank repaint strictly via `onDprMqlChange` (`counts[3]` increments +2, 0 resizes).
    const mqlResult = await evalJs(
      cdp,
      `(() => {
        const mod = window.__nveWasmMod;
        const captured = window.__nveCanvasCapturedMqls || [];
        const origDprDesc = Object.getOwnPropertyDescriptor(window, 'devicePixelRatio');
        const setDpr = (v) => Object.defineProperty(window, 'devicePixelRatio', { configurable: true, get: () => v });
        let resizeEvents = 0;
        const onWinResize = () => { resizeEvents += 1; };
        window.addEventListener('resize', onWinResize);
        const measure = () => {
          const c = document.querySelector('canvas[data-testid="metrics-sparkline-canvas"]');
          const r = c.getBoundingClientRect();
          const img = c.getContext('2d').getImageData(0, 0, c.width, c.height).data;
          let nonTransparent = 0;
          const colors = new Set();
          for (let i = 0; i < img.length; i += 4) {
            if (img[i + 3] > 0) {
              nonTransparent++;
              if (colors.size < 16) colors.add((img[i] << 16) | (img[i + 1] << 8) | img[i + 2]);
            }
          }
          return { width: c.width, height: c.height, cssW: r.width, cssH: r.height, nonTransparent, distinctColors: colors.size };
        };
        try {
          const startFires = mod.canvas_dpr_watcher_counts()[3];
          // The live listener is the most recently armed watcher query.
          const m0 = captured[captured.length - 1];
          if (!m0) return { error: 'no canvas DPR watcher MQL captured on Metrics mount' };

          // 1.5x -> 2.0x via MediaQueryListEvent('change') with ZERO resize event.
          setDpr(2.0);
          m0.mql.dispatchEvent(new MediaQueryListEvent('change', { matches: false, media: m0.query }));
          const fires1 = mod.canvas_dpr_watcher_counts()[3] - startFires;
          const snap20 = measure();
          const m1 = captured[captured.length - 1];

          // Re-firing stale m0 MUST NOT increment mql_fires (detached by armDpr).
          m0.mql.dispatchEvent(new MediaQueryListEvent('change', { matches: false, media: m0.query }));
          const firesAfterStale = mod.canvas_dpr_watcher_counts()[3] - startFires;

          // 2.0x -> 2.5x via freshly re-armed m1 with ZERO resize event.
          setDpr(2.5);
          m1.mql.dispatchEvent(new MediaQueryListEvent('change', { matches: false, media: m1.query }));
          const fires2 = mod.canvas_dpr_watcher_counts()[3] - startFires;
          const snap25 = measure();
          const m2 = captured[captured.length - 1];

          // Restore 1.5x cleanly before CDP override step.
          if (origDprDesc) {
            Object.defineProperty(window, 'devicePixelRatio', origDprDesc);
          } else {
            delete window.devicePixelRatio;
          }
          m2.mql.dispatchEvent(new MediaQueryListEvent('change', { matches: false, media: m2.query }));
          const fires3 = mod.canvas_dpr_watcher_counts()[3] - startFires;
          const m3 = captured[captured.length - 1];

          return {
            resizeEvents,
            q0: m0.query,
            q1: m1?.query || null,
            q2: m2?.query || null,
            q3: m3?.query || null,
            fires1,
            firesAfterStale,
            fires2,
            fires3,
            snap20,
            snap25,
          };
        } finally {
          window.removeEventListener('resize', onWinResize);
          if (origDprDesc) {
            Object.defineProperty(window, 'devicePixelRatio', origDprDesc);
          } else {
            delete window.devicePixelRatio;
          }
        }
      })()`
    );
    if (
      mqlResult.error ||
      mqlResult.resizeEvents !== 0 ||
      mqlResult.q0 !== "(resolution: 1.5dppx)" ||
      mqlResult.q1 !== "(resolution: 2dppx)" ||
      mqlResult.q2 !== "(resolution: 2.5dppx)" ||
      mqlResult.fires1 !== 1 ||
      mqlResult.firesAfterStale !== 1 ||
      mqlResult.fires2 !== 2 ||
      mqlResult.fires3 !== 3 ||
      Math.abs(mqlResult.snap20.width - Math.round(mqlResult.snap20.cssW * 2.0)) > 4 ||
      !(mqlResult.snap20.nonTransparent > 100 && mqlResult.snap20.distinctColors >= 2) ||
      Math.abs(mqlResult.snap25.width - Math.round(mqlResult.snap25.cssW * 2.5)) > 4 ||
      !(mqlResult.snap25.nonTransparent > 100 && mqlResult.snap25.distinctColors >= 2)
    ) {
      throw new Error(`[CanvasDPR] Pure matchMedia DPR re-arming/repaint failed: ${JSON.stringify(mqlResult)}`);
    }

    // Part B: Real CDP Emulation.setDeviceMetricsOverride 1.5x -> 2.0x (`resize` fallback path).
    await cdp.send("Emulation.setDeviceMetricsOverride", {
      width: 1280,
      height: 841,
      deviceScaleFactor: 2.0,
      mobile: false,
    });
    await waitForCondition(
      cdp,
      "Studio Metrics <canvas> backing store rescaled live from 1.5x to 2.0x via CDP override",
      () => {
        const c = document.querySelector('canvas[data-testid="metrics-sparkline-canvas"]');
        if (!c) return false;
        const r = c.getBoundingClientRect();
        return Math.abs(c.width - Math.round(r.width * 2.0)) <= 4;
      }
    );

    const at20 = await inspectCanvas();
    if (
      !at20 ||
      !(at20.width > at15.width) ||
      !(at20.height > at15.height) ||
      !(at20.nonTransparent > 100 && at20.distinctColors >= 2)
    ) {
      throw new Error(
        `[CanvasDPR] Live 1.5x->2.0x canvas repaint failed: at15=${JSON.stringify(at15)}, at20=${JSON.stringify(at20)}`
      );
    }
    if (capturePng && qaDir) {
      await capturePng(cdp, qaDir, "canvas-dpr-2.0x");
    }

    // Part C: Navigate away from Metrics to unmount `<canvas>` -> zero leaked DPR watchers and
    // final MQL listener detached.
    await clickElement(cdp, `document.querySelector('[data-testid="nav-board"]')`, "nav-board");
    await waitForCondition(
      cdp,
      "Studio Metrics <canvas> unmounted on navigation to Board",
      () => !document.querySelector('canvas[data-testid="metrics-sparkline-canvas"]')
    );
    const afterUnmount = await evalJs(
      cdp,
      `(() => {
        const mod = window.__nveWasmMod;
        const countsBefore = Array.from(mod.canvas_dpr_watcher_counts());
        const captured = window.__nveCanvasCapturedMqls || [];
        const last = captured[captured.length - 1];
        if (last) {
          last.mql.dispatchEvent(new MediaQueryListEvent('change', { matches: false, media: last.query }));
        }
        const countsAfter = Array.from(mod.canvas_dpr_watcher_counts());
        return { countsBefore, countsAfter };
      })()`
    );
    if (
      afterUnmount.countsBefore[0] !== 0 ||
      afterUnmount.countsBefore[1] !== 0 ||
      afterUnmount.countsBefore[2] !== 0 ||
      afterUnmount.countsAfter[3] !== afterUnmount.countsBefore[3]
    ) {
      throw new Error(
        `[CanvasDPR] Leaked canvas DPR watchers or attached MQL after unmount: ${JSON.stringify(afterUnmount)}`
      );
    }

    console.log(
      `    PASS Studio <canvas> live DPR (MQL 0-resize 1.5x->2.0x->2.5x fires=+${mqlResult.fires2}, CDP 1.5x ${at15.width}x${at15.height}px -> 2.0x ${at20.width}x${at20.height}px, 0 leaked watchers & detached MQL on unmount)`
    );
  } finally {
    await evalJs(
      cdp,
      `(() => {
        if (window.__nveCanvasOrigMatchMedia) {
          window.matchMedia = window.__nveCanvasOrigMatchMedia;
          delete window.__nveCanvasOrigMatchMedia;
          delete window.__nveCanvasCapturedMqls;
        }
      })()`
    );
    await cdp.send("Emulation.clearDeviceMetricsOverride");
  }
}
