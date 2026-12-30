#!/usr/bin/env node
/**
 * Zero-chromedriver Cargo runner for `wasm-bindgen-test` suites (both Node.js and real
 * headless Google Chrome via shared `hosts/web-shell/e2e/cdp.mjs`).
 *
 * Usage:
 *   CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $PWD/scripts/wasm-browser-test-runner.mjs" \
 *     cargo test -p nativeview-router --target wasm32-unknown-unknown --test wasm_browser
 */

import { spawn } from "node:child_process";
import {
  findChromeBinary,
  launchHeadlessChrome,
  connectFirstPage,
  evalJs,
  stopChrome,
} from "../hosts/web-shell/e2e/cdp.mjs";

const args = process.argv.slice(2);
if (args.length === 0) {
  console.error("usage: wasm-browser-test-runner.mjs <test.wasm> [args...]");
  process.exit(2);
}

const TIMEOUT_MS = Number(process.env.NV_WASM_TEST_TIMEOUT_MS || 45_000);

async function runBrowser(url) {
  const chromeBin = findChromeBinary();
  const chrome = await launchHeadlessChrome(chromeBin);
  let cdp = null;
  const pageErrors = [];
  try {
    cdp = await connectFirstPage(chrome);
    await cdp.send("Page.enable");
    await cdp.send("Runtime.enable");
    await cdp.send("Page.bringToFront");
    await cdp.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    cdp.on("Runtime.exceptionThrown", (params) => {
      const text = params?.exceptionDetails?.text || "uncaught exception";
      const desc = params?.exceptionDetails?.exception?.description || "";
      pageErrors.push(`${text}${desc ? `: ${desc}` : ""}`);
    });
    await cdp.send("Page.navigate", { url });

    const deadline = Date.now() + TIMEOUT_MS;
    let seen = "";
    let reloadAt = Date.now() + 10_000;
    while (Date.now() < deadline) {
      const state = await evalJs(
        cdp,
        `(() => {
          const el = document.getElementById('output');
          const text = el ? (el.textContent || '') : '';
          return { text };
        })()`
      );
      const text = state?.text || "";
      seen = text;
      // Now and then the test server never answers the request for the scripts; a new one it does.
      if (text.startsWith("Loading scripts") && Date.now() > reloadAt) {
        reloadAt = Date.now() + 10_000;
        await cdp.send("Page.navigate", { url });
      }
      if (text.includes("test result: ok.") || text.includes("test result: FAILED.")) {
        process.stdout.write(text.endsWith("\n") ? text : `${text}\n`);
        return text.includes("test result: ok.") && !text.includes("test result: FAILED.");
      }
      if (pageErrors.length > 0) {
        console.error("Browser runtime exception:\n" + pageErrors.join("\n"));
        if (text) process.stdout.write(text + "\n");
        return false;
      }
      await new Promise((r) => setTimeout(r, 50));
    }
    console.error(`Timed out after ${TIMEOUT_MS}ms waiting for wasm-bindgen-test results at ${url}, the page shows:\n${seen || "(nothing yet)"}`);
    return false;
  } finally {
    try {
      cdp?.close();
    } catch {}
    await stopChrome(chrome);
  }
}

async function main() {
  const runner = spawn("wasm-bindgen-test-runner", args, {
    env: {
      ...process.env,
      NO_HEADLESS: "1",
      WASM_BINDGEN_TEST_ADDRESS: "127.0.0.1:0",
    },
    stdio: ["inherit", "pipe", "pipe"],
  });

  let combined = "";
  let browserPromise = null;
  let browserPassed = false;

  const onChunk = (stream, chunk) => {
    const s = chunk.toString("utf8");
    combined += s;
    if (!browserPromise) {
      const m = combined.match(/http:\/\/127\.0\.0\.1:\d+/);
      if (m) {
        const url = m[0] + "/";
        browserPromise = runBrowser(url)
          .then((ok) => {
            browserPassed = ok;
          })
          .catch((err) => {
            console.error(err);
            browserPassed = false;
          })
          .finally(() => {
            try {
              runner.kill("SIGTERM");
            } catch {}
          });
      } else {
        stream.write(chunk);
      }
    }
  };

  runner.stdout.on("data", (c) => onChunk(process.stdout, c));
  runner.stderr.on("data", (c) => onChunk(process.stderr, c));

  const code = await new Promise((resolve) => {
    runner.once("exit", (c) => resolve(c ?? 1));
  });

  if (browserPromise) {
    await browserPromise;
    process.exit(browserPassed ? 0 : 1);
  }
  process.exit(code);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
