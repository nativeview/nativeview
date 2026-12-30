/**
 * Shared CDP interaction, geometry, and `nv pair` subprocess helpers for the
 * `hosts/web-shell/e2e` headless Chrome suite.
 */

import fs from "node:fs";
import path from "node:path";
import { spawn, spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { evalJs } from "./cdp.mjs";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);

export const WEB_SHELL_DIR = path.resolve(__dirname, "..");
export const REPO_ROOT = path.resolve(WEB_SHELL_DIR, "..", "..");

export const findByTestId = (tid) => `document.querySelector('#app [data-testid="${tid}"]')`;

/** 1-based line of the first line in `file` containing `needle`. */
export function lineOf(file, needle) {
  const idx = fs.readFileSync(file, "utf8").split("\n").findIndex((l) => l.includes(needle));
  if (idx < 0) throw new Error(`${needle} not found in ${file}`);
  return idx + 1;
}

export async function waitForCondition(cdp, description, fnSource, timeoutMs = 15000) {
  const deadline = Date.now() + timeoutMs;
  let lastError = null;
  while (Date.now() < deadline) {
    try {
      const ok = await evalJs(cdp, `Boolean((${fnSource})())`);
      if (ok) {
        return;
      }
    } catch (err) {
      lastError = err;
    }
    await new Promise((r) => setTimeout(r, 50));
  }
  const snapshot = await evalJs(
    cdp,
    `(() => ({
      url: location.href,
      innerWidth: window.innerWidth,
      innerHeight: window.innerHeight,
      appRect: document.getElementById('app')?.getBoundingClientRect()?.toJSON(),
      viewportMode: document.querySelector('[data-testid="workspace-root"]')?.getAttribute('data-viewport-mode'),
      hasMobileTopBar: Boolean(document.querySelector('[data-testid="mobile-top-bar"]')),
      hasDesktopSidebar: Boolean(document.querySelector('[data-testid="desktop-sidebar"]')),
      status: document.getElementById('nv-status')?.textContent,
      text: document.getElementById('app')?.innerText?.slice(0, 400),
    }))()`
  ).catch(() => null);
  throw new Error(
    `Timed out waiting for: ${description}\nLast error: ${lastError}\nDOM snapshot: ${JSON.stringify(snapshot, null, 2)}`
  );
}

export async function clickElement(cdp, selectorOrFinder, description) {
  const rect = await evalJs(
    cdp,
    `(async () => {
      const el = (${selectorOrFinder});
      if (!el) return null;
      el.scrollIntoView({ block: 'center', inline: 'center' });
      // A portal may still be moving when it first enters the top layer. Use the center
      // only once layout has given us the same bounds on consecutive animation frames.
      const deadline = performance.now() + 15000;
      let previous;
      while (el.isConnected && performance.now() < deadline) {
        await new Promise(requestAnimationFrame);
        const r = el.getBoundingClientRect();
        if (previous && r.x === previous.x && r.y === previous.y &&
            r.width === previous.width && r.height === previous.height) {
          return { x: r.left + r.width / 2, y: r.top + r.height / 2, w: r.width, h: r.height };
        }
        previous = r;
      }
      return null;
    })()`
  );
  if (!rect || rect.w <= 0 || rect.h <= 0) {
    throw new Error(`Clickable element not found or zero-sized: ${description} (${JSON.stringify(rect)})`);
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

export async function typeIntoInput(cdp, selector, text, description) {
  await clickElement(cdp, selector, description);
  // Select any existing text and replace via real CDP input events so browser focus/input listeners fire.
  await evalJs(
    cdp,
    `(() => {
      const el = (${selector});
      if (!el) throw new Error("Input not found: " + ${JSON.stringify(description)});
      el.focus();
      el.select?.();
      return document.activeElement === el;
    })()`
  );
  await cdp.send("Input.insertText", { text });
}

export async function pressKey(cdp, { key, code, windowsVirtualKeyCode = 0, modifiers = 0, text = "" }) {
  const downParams = {
    type: "keyDown",
    key,
    code,
    windowsVirtualKeyCode,
    modifiers,
  };
  if (text) {
    downParams.text = text;
    downParams.unmodifiedText = text;
  }
  await cdp.send("Input.dispatchKeyEvent", downParams);
  await cdp.send("Input.dispatchKeyEvent", {
    type: "keyUp",
    key,
    code,
    windowsVirtualKeyCode,
    modifiers,
  });
}

export function assertIncludes(haystack, needle, context) {
  if (!haystack.includes(needle)) {
    throw new Error(`Assertion failed (${context}): expected text to include ${JSON.stringify(needle)}.\nActual text:\n${haystack}`);
  }
}

export async function getAppText(cdp) {
  return (await evalJs(cdp, `document.getElementById('app')?.innerText || ''`)) || "";
}

export function resolveTargetDir() {
  const envDir = process.env.CARGO_TARGET_DIR;
  if (!envDir) {
    return path.join(REPO_ROOT, "target");
  }
  return path.isAbsolute(envDir) ? envDir : path.resolve(REPO_ROOT, envDir);
}

export function resolvePairArtifacts() {
  const targetDir = resolveTargetDir();
  const exeExt = process.platform === "win32" ? ".exe" : "";
  const libPrefix = process.platform === "win32" ? "" : "lib";
  const libExt =
    process.platform === "darwin" ? "dylib" : process.platform === "win32" ? "dll" : "so";

  const nvBin = path.join(targetDir, "debug", `nv${exeExt}`);
  const kitchenSinkDylib = path.join(targetDir, "debug", `${libPrefix}nativeview_example_kitchen_sink.${libExt}`);
  return { nvBin, kitchenSinkDylib };
}

export function ensurePairArtifacts() {
  const { nvBin, kitchenSinkDylib } = resolvePairArtifacts();
  console.log("==> Building nativeview-cli + nativeview-example-kitchen-sink for live pair E2E...");
  const res = spawnSync("cargo", ["build", "-p", "nativeview-example-kitchen-sink", "-p", "nativeview-cli"], {
    cwd: REPO_ROOT,
    stdio: "inherit",
  });
  if (res.status !== 0) {
    throw new Error(`cargo build -p nativeview-example-kitchen-sink -p nativeview-cli failed with exit code ${res.status}`);
  }
  if (!fs.existsSync(nvBin) || !fs.existsSync(kitchenSinkDylib)) {
    throw new Error(
      `Expected live pair artifacts after build:\n  nvBin=${nvBin} (exists=${fs.existsSync(nvBin)})\n  kitchenSinkDylib=${kitchenSinkDylib} (exists=${fs.existsSync(kitchenSinkDylib)})`
    );
  }
  return { nvBin, kitchenSinkDylib };
}

export async function stopChildProcess(proc) {
  if (!proc) return;
  if (proc.exitCode === null && !proc.killed) {
    try {
      proc.kill("SIGTERM");
    } catch {}
    await new Promise((resolve) => {
      const timer = setTimeout(() => {
        try {
          proc.kill("SIGKILL");
        } catch {}
        resolve();
      }, 3000);
      proc.once("exit", () => {
        clearTimeout(timer);
        resolve();
      });
    });
  }
}

export function launchPairServer(nvBin, dylibPath) {
  return new Promise((resolve, reject) => {
    const proc = spawn(
      nvBin,
      [
        "pair",
        "--dylib",
        dylibPath,
        "--host",
        "127.0.0.1",
        "--udp-port",
        "0",
        "--ws-port",
        "0",
      ],
      {
        cwd: REPO_ROOT,
        stdio: ["ignore", "pipe", "pipe"],
      }
    );

    let stdoutBuf = "";
    let stderrBuf = "";
    let settled = false;

    const fail = (err) => {
      if (settled) return;
      settled = true;
      clearTimeout(timeout);
      try {
        proc.kill("SIGKILL");
      } catch {}
      reject(err);
    };

    const timeout = setTimeout(() => {
      fail(
        new Error(
          `Timed out waiting for NV_PAIR_READY from nv pair.\nstdout:\n${stdoutBuf}\nstderr:\n${stderrBuf}`
        )
      );
    }, 15000);

    proc.stdout.on("data", (chunk) => {
      stdoutBuf += chunk.toString("utf8");
      const match = stdoutBuf.match(
        /^NV_PAIR_READY\s+ws=(\S+)\s+token=(\S+)\s+udp=(\S+)\s+tcp=(\S+)(?:\s+cert_hash=(\S+))?\s*$/m
      );
      if (match && !settled) {
        const [, wsUrl, token, udpAddr, tcpAddr] = match;
        const wsPort = Number(new URL(wsUrl).port);
        const udpPort = Number(udpAddr.split(":").pop());
        const tcpPort = Number(tcpAddr.split(":").pop());
        if (!(wsPort > 0 && udpPort > 0 && tcpPort === wsPort)) {
          fail(
            new Error(
              `Invalid resolved ports in NV_PAIR_READY: ws=${wsUrl} udp=${udpAddr} tcp=${tcpAddr}`
            )
          );
          return;
        }
        settled = true;
        clearTimeout(timeout);
        resolve({
          proc,
          wsUrl,
          token,
          udpAddr,
          tcpAddr,
          wsPort,
          udpPort,
          stdout: stdoutBuf,
        });
      }
    });

    proc.stderr.on("data", (chunk) => {
      stderrBuf += chunk.toString("utf8");
    });

    proc.on("error", (err) => {
      fail(new Error(`Failed to spawn nv pair (${nvBin}): ${err.message}`));
    });

    proc.on("exit", (code, signal) => {
      if (!settled) {
        fail(
          new Error(
            `nv pair exited before NV_PAIR_READY (code=${code}, signal=${signal}).\nstdout:\n${stdoutBuf}\nstderr:\n${stderrBuf}`
          )
        );
      }
    });
  });
}

export function assertNonCollapsedAndNonOverlapping(items, minW, minH, context) {
  if (!Array.isArray(items) || items.length === 0) {
    throw new Error(`Geometry assertion failed (${context}): empty item list`);
  }
  for (const item of items) {
    if (!(item.w >= minW && item.h >= minH)) {
      throw new Error(
        `Collapsed geometry (${context}): ${item.id} has ${item.w}x${item.h} (min ${minW}x${minH})`
      );
    }
  }
  for (let i = 0; i < items.length; i++) {
    for (let j = i + 1; j < items.length; j++) {
      const a = items[i];
      const b = items[j];
      const separated =
        a.right <= b.left + 1 ||
        b.right <= a.left + 1 ||
        a.bottom <= b.top + 1 ||
        b.bottom <= a.top + 1;
      if (!separated) {
        throw new Error(
          `Overlapping geometry (${context}): ${a.id} ${JSON.stringify(a)} overlaps ${b.id} ${JSON.stringify(b)}`
        );
      }
    }
  }
}
