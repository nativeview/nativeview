import crypto from "node:crypto";
import https from "node:https";
import { spawn } from "node:child_process";
import { assert, REPO_ROOT, SERVER_BIN, sleep, WEB_SHELL_DIR } from "./cdp.mjs";

// ============================================================================
// Pure CDP DOM tree helpers (ZERO page JS execution — works with JS DISABLED!)
// ============================================================================

export function walkDomNodes(node, visit) {
  if (!node) return;
  visit(node);
  if (Array.isArray(node.shadowRoots)) {
    for (const sr of node.shadowRoots) walkDomNodes(sr, visit);
  }
  if (Array.isArray(node.children)) {
    for (const ch of node.children) walkDomNodes(ch, visit);
  }
}

export function getAttr(node, name) {
  const attrs = node.attributes || [];
  for (let i = 0; i < attrs.length; i += 2) {
    if (attrs[i] === name) return attrs[i + 1];
  }
  return null;
}

export function extractText(node) {
  let out = "";
  walkDomNodes(node, (n) => {
    if (n.nodeType === 3 && n.nodeValue) out += n.nodeValue;
  });
  return out;
}

export async function inspectZeroJsDom(cdp) {
  const { root } = await cdp.send("DOM.getDocument", { depth: -1, pierce: true });
  const outputSlots = [];
  let hasShadowRoot = false;
  let hasScriptTag = false;
  let hasSinkIframe = false;
  let titleInputNodeId = null;
  let titleSubmitNodeId = null;

  walkDomNodes(root, (n) => {
    if (n.shadowRootType === "open") hasShadowRoot = true;
    if (n.nodeName === "SCRIPT") hasScriptTag = true;
    if (n.nodeName === "IFRAME" && getAttr(n, "name") === "nv-sink") hasSinkIframe = true;
    if (getAttr(n, "data-nv-slot") === "studio-live-output") {
      outputSlots.push(n);
    }
    const tid = getAttr(n, "data-testid");
    if (tid === "dsd-title-input" && n.nodeName === "INPUT") {
      titleInputNodeId = n.nodeId;
    } else if (tid === "dsd-title-input" && !titleInputNodeId) {
      // If data-testid sits on a wrapper around <input>, walk inside it.
      walkDomNodes(n, (sub) => {
        if (sub.nodeName === "INPUT" && !titleInputNodeId) titleInputNodeId = sub.nodeId;
      });
    }
    if (tid === "dsd-title-submit") {
      titleSubmitNodeId = n.nodeId;
    }
  });

  const latestSlot = outputSlots.length > 0 ? outputSlots[outputSlots.length - 1] : null;
  const fullText = latestSlot ? extractText(latestSlot) : extractText(root);
  let latestBox = null;
  let supersededVisibleCount = 0;
  const findRenderedBoxNode = (slotNode) => {
    let target = null;
    walkDomNodes(slotNode, (sub) => {
      if (!target && getAttr(sub, "data-testid") === "dsd-live-output") {
        target = sub;
      }
    });
    return target || (slotNode.children && slotNode.children[0]) || slotNode;
  };
  if (latestSlot) {
    const boxTarget = findRenderedBoxNode(latestSlot);
    try {
      const { model } = await cdp.send("DOM.getBoxModel", { nodeId: boxTarget.nodeId });
      latestBox = { width: model.width, height: model.height };
    } catch {}
    for (let i = 0; i < outputSlots.length - 1; i++) {
      const prevTarget = findRenderedBoxNode(outputSlots[i]);
      try {
        const { model } = await cdp.send("DOM.getBoxModel", { nodeId: prevTarget.nodeId });
        if (model && model.width > 0 && model.height > 0) supersededVisibleCount += 1;
      } catch {}
    }
  }
  return {
    hasShadowRoot,
    hasScriptTag,
    hasSinkIframe,
    outputSlotCount: outputSlots.length,
    supersededVisibleCount,
    latestText: fullText,
    latestBox,
    titleInputNodeId,
    titleSubmitNodeId,
  };
}

export async function clickNodeIdViaCdp(cdp, nodeId) {
  const { model } = await cdp.send("DOM.getBoxModel", { nodeId });
  const q = model.border; // [x1,y1, x2,y2, x3,y3, x4,y4]
  const x = (q[0] + q[2] + q[4] + q[6]) / 4;
  const y = (q[1] + q[3] + q[5] + q[7]) / 4;
  assert(model.width > 0 && model.height > 0, `nodeId ${nodeId} has zero box`);
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y, buttons: 0 });
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mousePressed",
    x,
    y,
    button: "left",
    clickCount: 1,
    buttons: 1,
  });
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mouseReleased",
    x,
    y,
    button: "left",
    clickCount: 1,
    buttons: 0,
  });
}

// ============================================================================
// Server & Native Rust Peer process drivers
// ============================================================================

export async function startStudioSyncServer() {
  const proc = spawn(SERVER_BIN, ["--web-dir", WEB_SHELL_DIR], {
    cwd: REPO_ROOT,
    stdio: ["ignore", "pipe", "pipe"],
  });
  let stderr = "";
  proc.stderr.on("data", (d) => {
    stderr += d.toString("utf8");
  });
  const info = {};
  let buf = "";
  await new Promise((resolve, reject) => {
    const timer = setTimeout(
      () => reject(new Error(`studio-sync-server startup timed out. stderr:\n${stderr}`)),
      15_000,
    );
    proc.stdout.on("data", (chunk) => {
      buf += chunk.toString("utf8");
      const lines = buf.split("\n");
      buf = lines.pop() || "";
      for (const line of lines) {
        const trimmed = line.trim();
        const eq = trimmed.indexOf("=");
        if (eq > 0) {
          info[trimmed.slice(0, eq)] = trimmed.slice(eq + 1);
        }
        if (trimmed === "READY=1") {
          clearTimeout(timer);
          resolve();
        }
      }
    });
    proc.on("exit", (code) => {
      clearTimeout(timer);
      reject(new Error(`studio-sync-server exited early (${code}). stderr:\n${stderr}`));
    });
  });
  return {
    proc,
    info,
    stderr: () => stderr,
    stop() {
      try {
        proc.kill("SIGTERM");
      } catch {}
    },
  };
}

export async function startNativeQuicPeer(serverInfo) {
  const proc = spawn(
    SERVER_BIN,
    [
      "--native-peer",
      "--quic-port",
      serverInfo.QUIC_PORT,
      "--cert-sha256",
      serverInfo.WIRE_CERT_SHA256,
      "--token",
      serverInfo.SYNC_TOKEN,
      "--room",
      serverInfo.ROOM_NAME,
      "--peer-id",
      "301",
      "--peer-name",
      "NativeRust",
    ],
    { cwd: REPO_ROOT, stdio: ["pipe", "pipe", "pipe"] },
  );
  let stderr = "";
  proc.stderr.on("data", (d) => {
    stderr += d.toString("utf8");
  });
  const lineQueue = [];
  let lineWaiter = null;
  let buf = "";
  proc.stdout.on("data", (chunk) => {
    buf += chunk.toString("utf8");
    const lines = buf.split("\n");
    buf = lines.pop() || "";
    for (const raw of lines) {
      const line = raw.trim();
      if (!line) continue;
      if (lineWaiter) {
        const w = lineWaiter;
        lineWaiter = null;
        w(line);
      } else {
        lineQueue.push(line);
      }
    }
  });
  const nextLine = (timeoutMs = 10_000) => {
    if (lineQueue.length > 0) return Promise.resolve(lineQueue.shift());
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        lineWaiter = null;
        reject(new Error(`Native peer timed out waiting for output. stderr:\n${stderr}`));
      }, timeoutMs);
      lineWaiter = (line) => {
        clearTimeout(timer);
        resolve(line);
      };
    });
  };
  const ready = await nextLine(12_000);
  assert(ready.startsWith("PEER_READY"), `Unexpected native peer startup line: ${ready}`);

  return {
    proc,
    async cmd(line) {
      proc.stdin.write(`${line}\n`);
      return nextLine(8_000);
    },
    async state() {
      const line = await this.cmd("STATE");
      assert(line.startsWith("STATE "), `Unexpected STATE line: ${line}`);
      return line;
    },
    async stop() {
      try {
        proc.stdin.write("QUIT\n");
      } catch {}
      await sleep(100);
      try {
        proc.kill("SIGTERM");
      } catch {}
    },
  };
}

export function sendCrossOriginCsrfPost(httpsOrigin) {
  return new Promise((resolve, reject) => {
    const url = new URL("/rooms/update-title", httpsOrigin);
    const body = "title=CsrfBlockedAttempt";
    const req = https.request(
      url,
      {
        method: "POST",
        rejectUnauthorized: false,
        headers: {
          "content-type": "application/x-www-form-urlencoded",
          "content-length": Buffer.byteLength(body),
          origin: "https://evil.example",
          "sec-fetch-site": "cross-site",
        },
      },
      (res) => {
        res.resume();
        res.on("end", () => resolve(res.statusCode));
      },
    );
    req.on("error", reject);
    req.write(body);
    req.end();
  });
}

export function sendCrossOriginWssUpgrade(wssUrl) {
  return new Promise((resolve, reject) => {
    const u = new URL(wssUrl.replace(/^wss:/, "https:"));
    const req = https.request(
      u,
      {
        method: "GET",
        rejectUnauthorized: false,
        headers: {
          Connection: "Upgrade",
          Upgrade: "websocket",
          "Sec-WebSocket-Version": "13",
          "Sec-WebSocket-Key": crypto.randomBytes(16).toString("base64"),
          Origin: "https://evil.example",
        },
      },
      (res) => {
        res.resume();
        res.on("end", () => resolve(res.statusCode));
      },
    );
    req.on("upgrade", (_res, socket) => {
      socket.destroy();
      resolve(101);
    });
    req.on("error", reject);
    req.end();
  });
}
