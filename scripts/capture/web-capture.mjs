#!/usr/bin/env node
/**
 * Zero-dependency headless Chrome CDP capture helper for `scripts/capture-demo-screenshots.sh`.
 *
 * Reuses `hosts/web-shell/e2e/cdp.mjs` (Node 22+ built-ins + global WebSocket/fetch).
 *
 * Modes:
 *   --mode web  Serve `--root` on 127.0.0.1, emulate `prefers-color-scheme`, wait for NV mount,
 *               capture 2x Retina PNG.
 *   --mode svg  Rasterize a local SVG file (e.g. `nativeview-tui-shell --screenshot out.svg`)
 *               to a crisp 2x Retina PNG with full system monospace font shaping.
 */

import fs from "node:fs";
import path from "node:path";
import {
  connectFirstPage,
  evalJs,
  findChromeBinary,
  launchHeadlessChrome,
  startStaticServer,
  stopChrome,
} from "../../hosts/web-shell/e2e/cdp.mjs";

function parseNumberFlag(flag, raw, allowZero = false) {
  const v = Number(raw);
  if (!Number.isFinite(v) || (allowZero ? v < 0 : v <= 0)) {
    throw new Error(
      `${flag} must be a finite number ${allowZero ? ">= 0" : "> 0"}, got '${raw}'`
    );
  }
  return v;
}

function parseArgs(argv) {
  const opts = {
    mode: "web",
    root: "",
    urlPath: "/index.html",
    input: "",
    out: "",
    theme: "dark",
    width: 1280,
    height: 800,
    scale: 2,
    waitExpr: "",
    hideSelector: "",
    timeoutMs: 30000,
    settleMs: 350,
  };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    const next = () => {
      if (i + 1 >= argv.length) throw new Error(`${a} requires a value`);
      return argv[++i];
    };
    switch (a) {
      case "--mode": opts.mode = next(); break;
      case "--root": opts.root = path.resolve(next()); break;
      case "--url-path": opts.urlPath = next(); break;
      case "--input": opts.input = path.resolve(next()); break;
      case "--out": opts.out = path.resolve(next()); break;
      case "--theme": opts.theme = next(); break;
      case "--width": opts.width = parseNumberFlag(a, next()); break;
      case "--height": opts.height = parseNumberFlag(a, next()); break;
      case "--scale": opts.scale = parseNumberFlag(a, next()); break;
      case "--wait-expr": opts.waitExpr = next(); break;
      case "--hide-selector": opts.hideSelector = next(); break;
      case "--timeout-ms": opts.timeoutMs = parseNumberFlag(a, next()); break;
      case "--settle-ms": opts.settleMs = parseNumberFlag(a, next(), true); break;
      case "-h":
      case "--help":
        console.log(
          "Usage: node scripts/capture/web-capture.mjs --mode <web|svg> --out <out.png> [options]"
        );
        process.exit(0);
      default:
        throw new Error(`Unknown argument: ${a}`);
    }
  }
  if (!opts.out) throw new Error("--out is required");
  if (opts.theme !== "dark" && opts.theme !== "light") {
    throw new Error(`--theme must be 'dark' or 'light', got '${opts.theme}'`);
  }
  if (opts.mode === "web" && !opts.root) {
    throw new Error("--root is required in --mode web");
  }
  if (opts.mode === "svg" && !opts.input) {
    throw new Error("--input is required in --mode svg");
  }
  return opts;
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function waitForExpr(cdp, expr, timeoutMs, errors) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (errors.length > 0) {
      throw new Error(`Page error while waiting for mount:\n${errors.join("\n")}`);
    }
    const ok = await evalJs(cdp, `Boolean(${expr})`);
    if (ok) return;
    await sleep(100);
  }
  const snippet = await evalJs(
    cdp,
    `JSON.stringify({ title: document.title, bodyText: (document.body?.innerText || "").slice(0, 300), nvNodes: document.querySelectorAll("[data-nv-node], [data-nv-id]").length })`
  );
  throw new Error(`Timed out after ${timeoutMs}ms waiting for demo mount (${expr}). Page state: ${snippet}`);
}

function validatePngBuffer(buf, outPath) {
  const pngSig = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  if (buf.length < 1024 || !buf.subarray(0, 8).equals(pngSig)) {
    throw new Error(`Captured output is not a valid PNG (${buf.length} bytes): ${outPath}`);
  }
  const w = buf.readUInt32BE(16);
  const h = buf.readUInt32BE(20);
  if (w === 0 || h === 0) {
    throw new Error(`Captured PNG has zero dimensions (${w}x${h}): ${outPath}`);
  }
  return { width: w, height: h };
}

async function runWebCapture(opts, cdp) {
  const { server, port } = await startStaticServer(opts.root);
  const errors = [];
  cdp.on("Runtime.exceptionThrown", (params) => {
    const desc =
      params?.exceptionDetails?.exception?.description ||
      params?.exceptionDetails?.text ||
      "unknown JS exception";
    errors.push(desc);
  });
  try {
    await cdp.send("Page.enable");
    await cdp.send("Runtime.enable");
    await cdp.send("Emulation.setDeviceMetricsOverride", {
      width: opts.width,
      height: opts.height,
      deviceScaleFactor: opts.scale,
      mobile: false,
    });
    await cdp.send("Emulation.setEmulatedMedia", {
      features: [{ name: "prefers-color-scheme", value: opts.theme }],
    });

    const urlPath = opts.urlPath.startsWith("/") ? opts.urlPath : `/${opts.urlPath}`;
    const targetUrl = `http://127.0.0.1:${port}${urlPath}`;
    await cdp.send("Page.navigate", { url: targetUrl });

    const defaultWait = `(
      document.readyState === "complete" &&
      (
        document.querySelectorAll("[data-nv-node], [data-nv-id], [data-test-id]").length > 3 ||
        Boolean(window.__nvController || window.__nvCameraDemo || window.__nvMotionHandle)
      )
    )`;
    await waitForExpr(cdp, opts.waitExpr || defaultWait, opts.timeoutMs, errors);

    if (opts.hideSelector) {
      await evalJs(
        cdp,
        `(() => {
          const style = document.createElement("style");
          style.textContent = ${JSON.stringify(`${opts.hideSelector} { display: none !important; }`)};
          document.head.appendChild(style);
          window.dispatchEvent(new Event("resize"));
        })()`
      );
    }

    await evalJs(
      cdp,
      `new Promise((resolve) => {
        const finish = () => requestAnimationFrame(() => requestAnimationFrame(resolve));
        if (document.fonts && document.fonts.ready) {
          document.fonts.ready.then(finish, finish);
        } else {
          finish();
        }
      })`
    );
    if (opts.settleMs > 0) await sleep(opts.settleMs);

    const shot = await cdp.send("Page.captureScreenshot", {
      format: "png",
      fromSurface: true,
    });
    const buf = Buffer.from(shot.data, "base64");
    const dim = validatePngBuffer(buf, opts.out);
    fs.mkdirSync(path.dirname(opts.out), { recursive: true });
    fs.writeFileSync(opts.out, buf);
    console.log(`Captured web (${opts.theme}) ${dim.width}x${dim.height} -> ${opts.out}`);
  } finally {
    server.closeAllConnections?.();
    await new Promise((r) => server.close(r));
  }
}

async function runSvgCapture(opts, cdp) {
  const svgText = fs.readFileSync(opts.input, "utf8");
  const bg = opts.theme === "light" ? "#f8fafc" : "#0d1117";
  const html = `<!doctype html>
<html>
<head><meta charset="utf-8" /><style>
  html, body {
    margin: 0; padding: 0;
    width: ${opts.width}px; height: ${opts.height}px;
    background: ${bg};
    overflow: hidden;
    display: flex; align-items: center; justify-content: center;
  }
  svg {
    width: 100%; height: 100%;
    display: block;
  }
</style></head>
<body>${svgText}</body>
</html>`;

  await cdp.send("Page.enable");
  await cdp.send("Runtime.enable");
  await cdp.send("Emulation.setDeviceMetricsOverride", {
    width: opts.width,
    height: opts.height,
    deviceScaleFactor: opts.scale,
    mobile: false,
  });
  await cdp.send("Page.setDocumentContent", {
    frameId: (await cdp.send("Page.getFrameTree")).frameTree.frame.id,
    html,
  });
  await evalJs(
    cdp,
    `new Promise((resolve) => {
      const finish = () => requestAnimationFrame(() => requestAnimationFrame(resolve));
      if (document.fonts && document.fonts.ready) {
        document.fonts.ready.then(finish, finish);
      } else {
        finish();
      }
    })`
  );
  const shot = await cdp.send("Page.captureScreenshot", {
    format: "png",
    fromSurface: true,
  });
  const buf = Buffer.from(shot.data, "base64");
  const dim = validatePngBuffer(buf, opts.out);
  fs.mkdirSync(path.dirname(opts.out), { recursive: true });
  fs.writeFileSync(opts.out, buf);
  console.log(`Rasterized SVG (${opts.theme}) ${dim.width}x${dim.height} -> ${opts.out}`);
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  const chromeBin = findChromeBinary();
  const chrome = await launchHeadlessChrome(chromeBin);
  let cdp = null;
  let stopped = false;
  const shutdown = async () => {
    if (stopped) return;
    stopped = true;
    try {
      if (cdp) cdp.close();
    } catch {}
    await stopChrome(chrome);
  };
  const onSigInt = () => {
    shutdown().finally(() => process.exit(130));
  };
  const onSigTerm = () => {
    shutdown().finally(() => process.exit(143));
  };
  process.once("SIGINT", onSigInt);
  process.once("SIGTERM", onSigTerm);
  try {
    cdp = await connectFirstPage(chrome);
    if (opts.mode === "svg") {
      await runSvgCapture(opts, cdp);
    } else if (opts.mode === "web") {
      await runWebCapture(opts, cdp);
    } else {
      throw new Error(`Unknown --mode '${opts.mode}' (expected 'web' or 'svg')`);
    }
  } finally {
    process.off("SIGINT", onSigInt);
    process.off("SIGTERM", onSigTerm);
    await shutdown();
  }
}

main().catch((err) => {
  console.error(`web-capture error: ${err?.stack || err}`);
  process.exit(1);
});
