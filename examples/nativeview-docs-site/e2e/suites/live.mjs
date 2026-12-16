import fs from "node:fs";
import path from "node:path";
import { realKey } from "../pass2.mjs";
import { assert, COLLAPSED_JS, createPageCdp } from "./harness.mjs";

/**
 * Section 4: Coordinated NV Islands (`/examples/studio/` & `/examples/kitchen-sink/`),
 * content-hashed staging hygiene, cold Frame-0 SSR, child-first key arbitration,
 * suspend/resume/persistence/reset, and flex content-height checks.
 */
export async function runLiveExamplesSuite({
  debugPort,
  origin,
  distDir,
  shotsDir,
  allowExampleFallback,
}) {
  console.log("==> [4/5] Verifying coordinated NV Islands (/examples/studio/ & /examples/kitchen-sink/)...");

  // 4a. Staging hygiene: zero legacy `_runtime/`, content-hashed `_islands/<slug>/<hash>/`
  assert(
    !fs.existsSync(path.join(distDir, "examples", "_runtime")),
    `Legacy ${distDir}/examples/_runtime/ must not exist`
  );
  const hasStagedStudio = fs.existsSync(path.join(distDir, "examples", "_islands", "studio"));
  const hasStagedKs = fs.existsSync(path.join(distDir, "examples", "_islands", "kitchen-sink"));
  const examplesLive = hasStagedStudio && hasStagedKs;
  if (!allowExampleFallback) {
    assert(
      hasStagedStudio && hasStagedKs,
      `Missing staged island bundles in ${distDir}/examples/_islands/{studio,kitchen-sink}; build with --with-examples or pass --allow-example-fallback`
    );
    for (const slug of ["studio", "kitchen-sink"]) {
      const slugDir = path.join(distDir, "examples", "_islands", slug);
      const entries = fs.readdirSync(slugDir, { withFileTypes: true }).filter((d) => d.isDirectory());
      assert(
        entries.length === 1 && /^[0-9a-f]{16}$/.test(entries[0].name),
        `Expected exactly one 16-hex content-hashed dir under examples/_islands/${slug}, got: ${entries.map((e) => e.name).join(", ")}`
      );
    }
  }

  // 4b. JS-disabled Cold Frame-0 SSR check for /examples/studio/ & /examples/kitchen-sink/
  for (const [slug, needle] of [
    ["studio", "AETHER"],
    ["kitchen-sink", "NV Kitchen Sink"],
  ]) {
    const resp = await fetch(`${origin}/examples/${slug}/`);
    assert(resp.status === 200, `Expected HTTP 200 for /examples/${slug}/, got ${resp.status}`);
    const html = await resp.text();
    assert(html.includes(`data-nv-island="island-${slug}" data-nv-hydrate="load"`), `/examples/${slug}/ missing data-nv-island`);
    assert(html.includes(`data-nv-app="${slug}"`), `/examples/${slug}/ missing data-nv-app`);
    assert(html.includes(`data-nv-src="`), `/examples/${slug}/ missing data-nv-src`);
    assert(html.includes(`data-nv-scope="island-${slug}"`), `/examples/${slug}/ missing data-nv-scope`);
    assert(html.includes(needle), `/examples/${slug}/ cold SSR missing Frame-0 content "${needle}"`);
    assert(html.includes("data-nv-ssr"), `/examples/${slug}/ cold SSR missing <style data-nv-ssr>`);
    assert(!html.includes("hydrate_docs_app"), `/examples/${slug}/ must NOT embed docs_site hydration bootstrap`);
    assert(!html.includes("nativeview_docs_site."), `/examples/${slug}/ must NOT preload nativeview_docs_site bundle`);
    assert(html.includes("data-nv-island-boot"), `/examples/${slug}/ missing standalone island boot script`);
    if (examplesLive) {
      assert(html.includes(`<link rel="modulepreload" href="/examples/_islands/${slug}/`), `/examples/${slug}/ missing island modulepreload`);
    }
  }
  console.log("    ✓ Cold Frame-0 SSR + content-hashed staging (zero _runtime/) verified for studio & kitchen-sink");

  const { cdp: exCdp } = await createPageCdp(debugPort);
  await exCdp.setViewport(1440, 900, false, 1);
  const exampleRequests = [];
  exCdp.ws.addEventListener("message", (ev) => {
    const msg = JSON.parse(typeof ev.data === "string" ? ev.data : ev.data.toString());
    if (msg.method === "Network.requestWillBeSent" && msg.params?.request?.url) {
      exampleRequests.push(msg.params.request.url);
    }
  });

  await exCdp.navigate(`${origin}/examples/studio/`);
  await exCdp.waitFor(
    `!!document.querySelector('[data-testid="example-island-page"]') && !!document.getElementById("island-studio")`,
    10000,
    "Studio island host render"
  );
  const studioMeta = await exCdp.eval(`({
    backTag: document.querySelector('[data-testid="portal-back-examples"]')?.tagName || "",
    backHref: document.querySelector('[data-testid="portal-back-examples"]')?.getAttribute("href") || "",
    switchStudioTag: document.querySelector('[data-testid="portal-switch-studio"]')?.tagName || "",
    switchKsTag: document.querySelector('[data-testid="portal-switch-kitchen-sink"]')?.tagName || "",
    suspendTag: document.querySelector('[data-testid="portal-suspend-btn"]')?.tagName || "",
    resetTag: document.querySelector('[data-testid="portal-reset-btn"]')?.tagName || "",
    iframeCount: document.querySelectorAll("iframe").length,
  })`);
  assert(studioMeta.iframeCount === 0, "Expected zero <iframe> elements on /examples/studio/");
  assert(
    studioMeta.backTag === "A" && studioMeta.backHref.includes("/examples") &&
    studioMeta.switchStudioTag === "A" && studioMeta.switchKsTag === "A" &&
    studioMeta.suspendTag === "BUTTON" && studioMeta.resetTag === "BUTTON",
    `Island toolbar controls must be semantic <a>/<button> elements: ${JSON.stringify(studioMeta)}`
  );

  if (allowExampleFallback && !hasStagedStudio) {
    console.log("    ! /examples/studio/ skipped live WASM checks (--allow-example-fallback with no staged bundles)");
  } else {
    // Wait for Studio island to reach either mounted or failed — failed is ALWAYS fatal.
    const studioFinal = await exCdp.waitFor(
      `(() => {
        const root = document.getElementById("island-studio");
        const st = root?.dataset?.nvIslandState || "";
        if (st === "failed") return "failed";
        if (st === "mounted" && (root.innerText || "").includes("AETHER")) return "mounted";
        return false;
      })()`,
      15000,
      "Studio Island mount"
    );
    assert(studioFinal === "mounted", `/examples/studio/ island failed to mount (state=${studioFinal})`);
    const hostInfo = await exCdp.eval(`({
      surfaces: document.__nvHost?.surfaces?.length || 0,
      owner: document.__nvHost?.islands?.["island-studio"]?.owner,
      hasDocsRuntime: !!window.__NV_DOCS__,
    })`);
    assert(hostInfo.surfaces === 1, `Expected 1 standalone island surface in document.__nvHost, got ${hostInfo.surfaces}`);
    assert(hostInfo.owner === 0, `Expected standalone island owner === 0, got ${hostInfo.owner}`);
    assert(!hostInfo.hasDocsRuntime, `/examples/studio/ must NOT boot window.__NV_DOCS__`);
    assert(
      !exampleRequests.some((u) => u.includes("nativeview_docs_site")),
      `/examples/studio/ fetched parent docs_site bundle! Requests: ${exampleRequests.join(", ")}`
    );
    await new Promise((r) => setTimeout(r, 250));
    await exCdp.capturePng(path.join(shotsDir, "example-studio-live.png"));
    console.log(`    ✓ /examples/studio/ standalone Island mounted (surfaces=${hostInfo.surfaces}, owner=0, zero docs_site.wasm, example-studio-live.png captured)`);

    // 4c. Child-first key arbitration on Studio: real PRIMARY+K inside Studio opens Studio's
    //     command palette, NEVER the host docs' search dialog; real Escape closes Studio's palette.
    const primaryMod = process.platform === "darwin" ? 4 : 2;
    await exCdp.eval(`(() => {
      const root = document.getElementById("island-studio");
      const target = root.querySelector('[data-testid="btn-command-palette"]') || root.querySelector('button, [tabindex]') || root;
      if (typeof target.focus === "function") target.focus();
    })()`);
    await realKey(exCdp, { key: "k", code: "KeyK", keyCode: 75, modifiers: primaryMod });
    await exCdp.waitFor(
      `document.querySelector('#island-studio [data-testid="command-palette"]')?.matches(":modal") === true`,
      4000,
      "Studio child-first Cmd+K opens Studio command palette"
    );
    const hostSearchWhileStudio = await exCdp.eval(
      `document.querySelector('[data-testid="docs-search-dialog"]')?.matches(":modal") === true`
    );
    assert(!hostSearchWhileStudio, "Child-first key arbitration failed: Studio Cmd+K leaked to host docs-search-dialog!");
    await realKey(exCdp, { key: "Escape", code: "Escape", keyCode: 27 });
    await exCdp.waitFor(
      `(() => {
        const dlg = document.querySelector('#island-studio [data-testid="command-palette"]');
        return !dlg || !dlg.matches(":modal");
      })()`,
      4000,
      "Escape closes Studio command palette"
    );
    console.log("    ✓ Child-first key arbitration verified: Studio consumed Cmd+K without opening host search");

    // 4d. Suspend Studio -> navigate to Kitchen Sink -> verify direct standalone boot & zero docs_site.wasm
    await exCdp.eval(`document.querySelector('[data-testid="portal-suspend-btn"]').click()`);
    await exCdp.waitFor(
      `document.getElementById("island-studio")?.dataset?.nvIslandState === "paused"`,
      5000,
      "Studio Island paused before switch"
    );
    await exCdp.eval(`document.querySelector('[data-testid="portal-switch-kitchen-sink"]').click()`);
    const ksFinal = await exCdp.waitFor(
      `(() => {
        const root = document.getElementById("island-kitchen-sink");
        const st = root?.dataset?.nvIslandState || "";
        if (st === "failed") return "failed";
        const txt = root?.innerText || "";
        if (st === "mounted" && txt.includes("NV Kitchen Sink") && txt.includes("Count: 0")) return "mounted";
        return false;
      })()`,
      15000,
      "Kitchen Sink Island standalone boot + Count: 0 render"
    );
    assert(ksFinal === "mounted", `/examples/kitchen-sink/ island failed to mount (state=${ksFinal})`);
    const switchState = await exCdp.eval(`({
      staleStudio: !!document.getElementById("island-studio"),
      suspendLabel: (document.querySelector('[data-testid="portal-suspend-btn"]')?.textContent || "").trim(),
      owner: document.__nvHost?.islands?.["island-kitchen-sink"]?.owner,
      hasDocsRuntime: !!window.__NV_DOCS__,
    })`);
    assert(!switchState.staleStudio, "Stale #island-studio DOM remained after switch!");
    assert(switchState.suspendLabel === "Suspend", `Suspend label mismatch (button="${switchState.suspendLabel}")`);
    assert(switchState.owner === 0, `Expected standalone kitchen-sink owner === 0, got ${switchState.owner}`);
    assert(!switchState.hasDocsRuntime, `/examples/kitchen-sink/ must NOT boot window.__NV_DOCS__`);
    assert(
      !exampleRequests.some((u) => u.includes("nativeview_docs_site")),
      `/examples/kitchen-sink/ fetched parent docs_site bundle! Requests: ${exampleRequests.join(", ")}`
    );
    console.log("    ✓ Standalone switch studio(paused) -> kitchen-sink verified (owner=0, zero docs_site.wasm)");

    // 4f. Live theme propagation (CHANNEL_ID_THEME) from docs host -> Kitchen Sink island
    const ksBgDark = await exCdp.eval(`(() => {
      const el = document.querySelector('#island-kitchen-sink [data-testid="kitchen-sink-root"]');
      return el ? getComputedStyle(el).backgroundColor : "";
    })()`);
    assert(
      ksBgDark && ksBgDark !== "rgba(0, 0, 0, 0)" && ksBgDark !== "transparent",
      `Expected painted dark background on kitchen-sink-root, got ${JSON.stringify(ksBgDark)}`
    );
    await exCdp.eval(`document.querySelector('[data-testid="docs-theme-mode-option-light"]').click()`);
    await exCdp.waitFor(
      `(() => {
        const el = document.querySelector('#island-kitchen-sink [data-testid="kitchen-sink-root"]');
        const bg = el ? getComputedStyle(el).backgroundColor : "";
        return bg !== "" && bg !== "rgba(0, 0, 0, 0)" && bg !== ${JSON.stringify(ksBgDark)};
      })()`,
      5000,
      "Kitchen Sink island live light theme via CHANNEL_ID_THEME"
    );
    await exCdp.eval(`document.querySelector('[data-testid="docs-theme-mode-option-system"]').click()`);
    await exCdp.waitFor(
      `(() => {
        const el = document.querySelector('#island-kitchen-sink [data-testid="kitchen-sink-root"]');
        return (el ? getComputedStyle(el).backgroundColor : "") === ${JSON.stringify(ksBgDark)};
      })()`,
      5000,
      "Kitchen Sink island dark theme restore via CHANNEL_ID_THEME"
    );
    console.log(`    ✓ Live theme propagation over CHANNEL_ID_THEME verified (dark=${ksBgDark})`);

    // 4g. Suspend ignores clicks, Resume preserves state, Persistence survives reload, Reset clears storage across reload
    const clickKsInc = `(() => {
      const root = document.getElementById("island-kitchen-sink");
      const btn = root.querySelector('[data-testid="ks-counter-inc"]')
        || Array.from(root.querySelectorAll("[data-nv-id]")).find((el) => el.textContent && el.textContent.trim() === "Increment +");
      if (!btn) throw new Error("Kitchen Sink Increment + button not found");
      btn.click();
    })()`;
    await exCdp.eval(clickKsInc);
    await exCdp.waitFor(
      `(document.getElementById("island-kitchen-sink")?.innerText || "").includes("Count: 1")`,
      5000,
      "Kitchen Sink Island increment Count: 0 -> 1"
    );

    // Pause -> click ignored while suspended -> Resume preserves Count: 1
    await exCdp.eval(`document.querySelector('[data-testid="portal-suspend-btn"]').click()`);
    await exCdp.waitFor(
      `document.getElementById("island-kitchen-sink")?.dataset?.nvIslandState === "paused"`,
      5000,
      "Kitchen Sink Island paused"
    );
    await exCdp.eval(clickKsInc);
    await new Promise((r) => setTimeout(r, 200));
    const countWhilePaused = await exCdp.eval(`(document.getElementById("island-kitchen-sink")?.innerText || "").includes("Count: 1")`);
    assert(countWhilePaused, "Suspended island processed a click while paused!");

    await exCdp.eval(`document.querySelector('[data-testid="portal-suspend-btn"]').click()`);
    await exCdp.waitFor(
      `document.getElementById("island-kitchen-sink")?.dataset?.nvIslandState === "resumed" && (document.getElementById("island-kitchen-sink")?.innerText || "").includes("Count: 1")`,
      5000,
      "Kitchen Sink Island resumed with Count: 1 intact"
    );

    // Increment after resume -> wait for debounced snapshot save -> reload -> Count: 2 restored!
    await exCdp.eval(clickKsInc);
    await exCdp.waitFor(
      `(document.getElementById("island-kitchen-sink")?.innerText || "").includes("Count: 2")`,
      5000,
      "Kitchen Sink Island increment after resume Count: 1 -> 2"
    );
    await new Promise((r) => setTimeout(r, 600));
    await exCdp.navigate(`${origin}/examples/kitchen-sink/`);
    const ksAfterReload = await exCdp.waitFor(
      `(() => {
        const root = document.getElementById("island-kitchen-sink");
        const st = root?.dataset?.nvIslandState || "";
        if (st === "failed") return "failed";
        if (st === "mounted" && (root.innerText || "").includes("Count: 2")) return "mounted";
        return false;
      })()`,
      15000,
      "Kitchen Sink Island restored Count: 2 after reload"
    );
    assert(ksAfterReload === "mounted", `Kitchen Sink Island did not restore Count: 2 after reload (${ksAfterReload})`);

    // Reset clears in-place AND persists cleared state across reload (Count: 0)!
    await exCdp.eval(`document.querySelector('[data-testid="portal-reset-btn"]').click()`);
    await exCdp.waitFor(
      `(document.getElementById("island-kitchen-sink")?.innerText || "").includes("Count: 0")`,
      5000,
      "Kitchen Sink Island reset Count: 2 -> 0"
    );
    await new Promise((r) => setTimeout(r, 300));
    await exCdp.navigate(`${origin}/examples/kitchen-sink/`);
    const ksAfterResetReload = await exCdp.waitFor(
      `(() => {
        const root = document.getElementById("island-kitchen-sink");
        const st = root?.dataset?.nvIslandState || "";
        if (st === "failed") return "failed";
        if (st === "mounted" && (root.innerText || "").includes("Count: 0")) return "mounted";
        return false;
      })()`,
      15000,
      "Kitchen Sink Island stays Count: 0 after reset + reload"
    );
    assert(ksAfterResetReload === "mounted", `Kitchen Sink Island did not stay Count: 0 after reset + reload (${ksAfterResetReload})`);
    console.log("    ✓ Suspend/ignore-click/Resume, persistence across reload (Count: 2), and Reset persistence across reload (Count: 0) verified");

    const collapsedExpr = `${COLLAPSED_JS}(document)`;
    for (const slug of ["studio", "kitchen-sink"]) {
      for (const [vw, vh, mob] of [[1440, 900, false], [390, 844, true]]) {
        await exCdp.setViewport(vw, vh, mob, mob ? 2 : 1);
        await exCdp.navigate(`${origin}/examples/${slug}/`);
        await exCdp.waitFor(
          `(() => {
            const root = document.getElementById("island-${slug}");
            if (root?.dataset?.nvIslandState === "failed") throw new Error("${slug} island failed");
            return root?.dataset?.nvIslandState === "mounted" && (root.querySelectorAll(".nv").length || 0) > 20;
          })()`,
          15000,
          `${slug} ${vw}px live island render`
        );
        await new Promise((r) => setTimeout(r, 300));
        const collapsed = await exCdp.eval(collapsedExpr);
        assert(collapsed.length === 0, `/examples/${slug}/ ${vw}px: flex items collapsed below their content: ${collapsed.join(" | ")}`);
      }
    }
    console.log("    ✓ /examples/{studio,kitchen-sink}/ keep every flex item at its content height (1440 + 390px)");
  }

  const exErrors = examplesLive
    ? exCdp.consoleErrors
    : exCdp.consoleErrors.filter((e) => !e.includes("island-studio failed to load") && !e.includes("island-kitchen-sink failed to load"));
  assert(exErrors.length === 0, `Examples console errors: ${exErrors.join(" | ")}`);
  assert(exCdp.pageErrors.length === 0, `Examples page errors: ${exCdp.pageErrors.join(" | ")}`);
  exCdp.close();

  return examplesLive;
}
