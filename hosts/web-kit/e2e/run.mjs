#!/usr/bin/env node
/**
 * Automated Vite production build + live headless Chrome CDP E2E for `hosts/web-kit/example/`.
 *
 * Zero extra npm dependencies in this runner: reuses `hosts/web-shell/e2e/cdp.mjs` over Node 22+
 * built-ins (`http`, `fs`, `child_process`, global `WebSocket`, global `fetch`).
 *
 * Usage:
 *   node hosts/web-kit/e2e/run.mjs [--skip-pkg-build] [--skip-vite-build]
 */

import fs from "node:fs";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import {
  connectFirstPage,
  evalJs,
  findChromeBinary,
  launchHeadlessChrome,
  startStaticServer,
  stopChrome,
} from "../../web-shell/e2e/cdp.mjs";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const WEB_KIT_DIR = path.resolve(__dirname, "..");
const EXAMPLE_DIR = path.join(WEB_KIT_DIR, "example");
const REPO_ROOT = path.resolve(WEB_KIT_DIR, "../..");
const EMBED_PKG_DIR = path.join(REPO_ROOT, "target", "embed-card-web-pkg");
const DIST_DIR = path.join(EXAMPLE_DIR, "dist");

function parseArgs(argv) {
  let skipPkgBuild = false;
  let skipViteBuild = false;
  for (const arg of argv) {
    if (arg === "--skip-pkg-build") skipPkgBuild = true;
    else if (arg === "--skip-vite-build") skipViteBuild = true;
    else if (arg === "-h" || arg === "--help") {
      console.log("Usage: node hosts/web-kit/e2e/run.mjs [--skip-pkg-build] [--skip-vite-build]");
      process.exit(0);
    } else {
      throw new Error(`Unknown argument: ${arg}`);
    }
  }
  return { skipPkgBuild, skipViteBuild };
}

function runCmd(cmd, args, cwd, label) {
  console.log(`==> ${label}...`);
  const res = spawnSync(cmd, args, {
    cwd,
    stdio: "inherit",
    env: { ...process.env, RUSTC_WRAPPER: "", CARGO_INCREMENTAL: "0" },
  });
  if (res.status !== 0) {
    throw new Error(`${label} failed with exit code ${res.status}`);
  }
}

async function waitFor(cdp, desc, fn, timeoutMs = 15000) {
  const deadline = Date.now() + timeoutMs;
  const expr = `(${fn.toString()})()`;
  while (Date.now() < deadline) {
    const val = await evalJs(cdp, expr);
    if (val) return val;
    await new Promise((r) => setTimeout(r, 80));
  }
  const snapshot = await evalJs(cdp, `document.body?.innerText || ""`);
  throw new Error(`Timed out waiting for: ${desc}\n--- page text ---\n${snapshot}`);
}

async function clickByEval(cdp, selectorExpr, label) {
  const rect = await evalJs(
    cdp,
    `(() => {
      const el = ${selectorExpr};
      if (!el) return null;
      el.scrollIntoView({ block: "center", inline: "center" });
      const r = el.getBoundingClientRect();
      return { x: r.left + r.width / 2, y: r.top + r.height / 2, w: r.width, h: r.height };
    })()`
  );
  if (!rect || rect.w <= 0 || rect.h <= 0) {
    throw new Error(`Cannot click "${label}": element missing or zero-sized (${JSON.stringify(rect)})`);
  }
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mouseMoved",
    x: rect.x,
    y: rect.y,
    button: "none",
  });
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mousePressed",
    x: rect.x,
    y: rect.y,
    button: "left",
    clickCount: 1,
  });
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mouseReleased",
    x: rect.x,
    y: rect.y,
    button: "left",
    clickCount: 1,
  });
}

async function main() {
  const { skipPkgBuild, skipViteBuild } = parseArgs(process.argv.slice(2));

  if (!skipPkgBuild || !fs.existsSync(path.join(EMBED_PKG_DIR, "package.json"))) {
    runCmd(
      "cargo",
      [
        "run",
        "--locked",
        "-p",
        "nativeview-cli",
        "--",
        "build",
        "examples/embed-card",
        "--target",
        "web-pkg",
        "--out",
        EMBED_PKG_DIR,
      ],
      REPO_ROOT,
      "Building @nativeview/embed-card web-pkg"
    );
  }

  if (!skipViteBuild || !fs.existsSync(path.join(DIST_DIR, "index.html"))) {
    if (!fs.existsSync(path.join(EXAMPLE_DIR, "node_modules"))) {
      runCmd("npm", ["install", "--no-audit", "--no-fund"], EXAMPLE_DIR, "Installing hosts/web-kit/example deps");
    }
    runCmd("npm", ["run", "build"], EXAMPLE_DIR, "Building hosts/web-kit/example (tsc + vite build)");
  }

  const chromeBin = findChromeBinary();
  const { server, port } = await startStaticServer(DIST_DIR);
  const baseUrl = `http://127.0.0.1:${port}`;
  let chrome = null;
  let cdp = null;

  try {
    console.log(`==> Serving ${DIST_DIR} at ${baseUrl}`);
    chrome = await launchHeadlessChrome(chromeBin);
    cdp = await connectFirstPage(chrome);
    await cdp.send("Page.enable");
    await cdp.send("Runtime.enable");

    const errors = [];
    cdp.on("Runtime.exceptionThrown", (params) => {
      const desc = params?.exceptionDetails?.exception?.description || params?.exceptionDetails?.text || "unknown";
      errors.push(`Runtime.exceptionThrown: ${desc}`);
    });
    cdp.on("Runtime.consoleAPICalled", (params) => {
      if (params?.type === "error") {
        const msg = (params.args || []).map((a) => a.value ?? a.description ?? "").join(" ");
        errors.push(`console.error: ${msg}`);
      }
    });

    await cdp.send("Page.navigate", { url: `${baseUrl}/` });

    // 1. Initial mount: Primary EmbedCard renders title, count=3, LIVE badge, SVG icon, 4 tags.
    await waitFor(cdp, "Primary EmbedCard mounted with initial props", () => {
      const root = document.querySelector('[data-testid="embed-card-root"]');
      const title = root?.querySelector('[data-testid="embed-card-title"]')?.textContent || "";
      const count = root?.querySelector('[data-testid="embed-card-count"]')?.textContent || "";
      const badge = root?.querySelector('[data-testid="embed-card-badge"]')?.textContent || "";
      const iconEl = root?.querySelector('[data-testid="embed-card-icon"]');
      const iconSvg = iconEl?.tagName?.toLowerCase() === "svg" ? iconEl : iconEl?.querySelector("svg");
      const tags = root?.querySelectorAll('[data-testid^="embed-card-tag-"]') || [];
      return (
        title.includes("Primary Embed Card") &&
        count.includes("Count: 3") &&
        badge.includes("LIVE") &&
        Boolean(iconSvg) &&
        tags.length === 4
      );
    });

    // 2. Host prop update: clicking React "Host +1 (3)" updates WASM count -> 4.
    await clickByEval(
      cdp,
      `Array.from(document.querySelectorAll("button")).find((b) => b.textContent?.includes("Host +1"))`,
      "Host +1"
    );
    await waitFor(cdp, "WASM card count updated to 4 from React host prop", () =>
      (document.querySelector('[data-testid="embed-card-count"]')?.textContent || "").includes("Count: 4")
    );

    // 3. Outbound event: clicking WASM "+1 Increment" updates count -> 5 and logs onIncrement.
    await clickByEval(cdp, `document.querySelector('[data-testid="embed-card-increment"]')`, "WASM +1 Increment");
    await waitFor(cdp, "WASM outbound onIncrement received by React host", () => {
      const count = document.querySelector('[data-testid="embed-card-count"]')?.textContent || "";
      const log = document.body.innerText || "";
      return count.includes("Count: 5") && log.includes("onIncrement(newCount=5, source=button)");
    });

    // 4. Outbound tag select: clicking WASM tag #2 ("light-dom") updates status & logs onTagSelect.
    await clickByEval(cdp, `document.querySelector('[data-testid="embed-card-tag-2"]')`, "WASM tag #light-dom");
    await waitFor(cdp, "WASM outbound onTagSelect received by React host", () => {
      const status = document.querySelector('[data-testid="embed-card-status"]')?.textContent || "";
      const log = document.body.innerText || "";
      return status.includes("Selected: light-dom") && log.includes("onTagSelect(index=2, tag=light-dom)");
    });

    // 5. Imperative command: clicking React "Imperative Reset" calls cardRef.current.resetCount() -> 0.
    await clickByEval(
      cdp,
      `Array.from(document.querySelectorAll("button")).find((b) => b.textContent?.includes("Imperative Reset"))`,
      "Imperative Reset"
    );
    await waitFor(cdp, "Imperative resetCount() reset WASM card to Count: 0", () =>
      (document.querySelector('[data-testid="embed-card-count"]')?.textContent || "").includes("Count: 0")
    );

    // 6. Tone & Badge toggles: Sunset theme color + badge unmount.
    await clickByEval(
      cdp,
      `Array.from(document.querySelectorAll("button")).find((b) => b.textContent?.includes("Badge:"))`,
      "Toggle Badge Off"
    );
    await waitFor(cdp, "Badge unmounted", () => !document.querySelector('[data-testid="embed-card-badge"]'));

    await clickByEval(
      cdp,
      `Array.from(document.querySelectorAll("button")).find((b) => b.textContent?.includes("Tone: Sunset"))`,
      "Tone: Sunset"
    );
    await waitFor(cdp, "Sunset background color applied", () => {
      const el = document.querySelector('[data-testid="embed-card-root"]');
      return el && getComputedStyle(el).backgroundColor === "rgb(35, 19, 26)";
    });

    // 7. Multi-surface sharing one @nativeview/web runtime.
    await clickByEval(
      cdp,
      `Array.from(document.querySelectorAll("button")).find((b) => b.textContent?.includes("Multi-Surface:"))`,
      "Enable Multi-Surface"
    );
    await waitFor(cdp, "Two independent EmbedCard surfaces mounted", () => {
      const roots = document.querySelectorAll('[data-testid="embed-card-root"]');
      return (
        roots.length === 2 &&
        (roots[1].querySelector('[data-testid="embed-card-title"]')?.textContent || "").includes("Secondary Surface") &&
        (roots[1].querySelector('[data-testid="embed-card-badge"]')?.textContent || "").includes("SURFACE 2")
      );
    });
    await clickByEval(
      cdp,
      `document.querySelectorAll('[data-testid="embed-card-increment"]')[1]`,
      "Secondary surface +1 Increment"
    );
    await waitFor(cdp, "Secondary surface outbound event independent of primary surface", () => {
      const roots = document.querySelectorAll('[data-testid="embed-card-root"]');
      const primaryCount = roots[0]?.querySelector('[data-testid="embed-card-count"]')?.textContent || "";
      const log = document.body.innerText || "";
      return primaryCount.includes("Count: 0") && log.includes("surface2 onIncrement(1)");
    });

    if (errors.length > 0) {
      throw new Error(`Browser errors during web-kit E2E:\n${errors.join("\n")}`);
    }
    console.log("==> PASS: hosts/web-kit/example Vite build + live Chrome CDP E2E (7/7 assertions, 0 errors)");
  } finally {
    try {
      cdp?.close();
    } catch {}
    await stopChrome(chrome);
    await new Promise((r) => server.close(r));
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
