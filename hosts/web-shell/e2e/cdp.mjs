/**
 * Shared headless Chrome + CDP plumbing for the web E2E suite (`run.mjs`) and the browser
 * DOM-sync benchmark (`packages/tools/web-dom-bench/run.mjs`). Composes the canonical
 * Chrome/CDP core in `scripts/e2e/chrome_cdp.mjs`.
 */

import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import {
  CdpClient,
  connectFirstPage,
  evalJs,
  findChromeBinary,
  launchHeadlessChrome as launchSharedChrome,
  stopChrome,
} from "../../../scripts/e2e/chrome_cdp.mjs";

export { CdpClient, connectFirstPage, evalJs, findChromeBinary, stopChrome };

export const MIME_TYPES = {
  ".html": "text/html; charset=utf-8",
  ".js": "application/javascript; charset=utf-8",
  ".mjs": "application/javascript; charset=utf-8",
  ".wasm": "application/wasm",
  ".css": "text/css; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".png": "image/png",
  ".svg": "image/svg+xml",
  ".ico": "image/x-icon",
};

/** Serves `rootDir` on an ephemeral 127.0.0.1 port. */
export function startStaticServer(rootDir) {
  return new Promise((resolve, reject) => {
    const server = http.createServer((req, res) => {
      const reqUrl = new URL(req.url || "/", "http://127.0.0.1");
      let relPath = decodeURIComponent(reqUrl.pathname);
      if (relPath === "/") {
        relPath = "/index.html";
      }
      const absPath = path.resolve(rootDir, "." + relPath);
      if (!absPath.startsWith(rootDir)) {
        res.writeHead(403);
        res.end("Forbidden");
        return;
      }
      fs.stat(absPath, (err, stat) => {
        if (err || !stat.isFile()) {
          res.writeHead(404);
          res.end("Not Found");
          return;
        }
        const ext = path.extname(absPath).toLowerCase();
        res.writeHead(200, {
          "Content-Type": MIME_TYPES[ext] || "application/octet-stream",
          "Cache-Control": "no-store",
        });
        fs.createReadStream(absPath).pipe(res);
      });
    });
    server.on("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const addr = server.address();
      resolve({ server, port: addr.port });
    });
  });
}

/** Starts headless Chrome; `extraArgs` go before the initial page (for example `--js-flags=--jitless`). */
export function launchHeadlessChrome(chromeBin, extraArgs = []) {
  return launchSharedChrome(chromeBin, {
    profilePrefix: "nv-web-e2e-chrome-",
    windowSize: "1280,840",
    fakeMedia: true,
    extraArgs,
  });
}

