import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import http from "node:http";
import { tmpdir } from "node:os";
import path from "node:path";
import { Readable } from "node:stream";
import test from "node:test";

import { IMMUTABLE_CACHE_CONTROL, LISTING_CACHE_CONTROL } from "../src/policy.mjs";
import { handleRequest } from "../src/worker.mjs";
import { createMockCtx, createMockEdgeCache, createMockR2Bucket } from "./helpers.mjs";

const BUCKET_NAME = "nv-test-cache";

function hasKacheBinary() {
  const probe = spawnSync("kache", ["--version"], { encoding: "utf8" });
  return probe.status === 0;
}

/**
 * Runs a child process asynchronously so Node's HTTP server keeps serving requests.
 */
function runAsync(cmd, args, options) {
  return new Promise((resolve, reject) => {
    const child = spawn(cmd, args, { ...options, stdio: ["ignore", "pipe", "pipe"] });
    let stdout = "";
    let stderr = "";
    child.stdout.on("data", (chunk) => {
      stdout += chunk.toString("utf8");
    });
    child.stderr.on("data", (chunk) => {
      stderr += chunk.toString("utf8");
    });
    child.on("error", reject);
    child.on("close", (code, signal) => {
      resolve({ status: code, signal, stdout, stderr });
    });
  });
}

/**
 * Starts a local HTTP server wrapping `handleRequest()` with an optional seed-phase PUT hook.
 */
async function startWorkerHttpServer(r2, getEdgeCache, isSeedWritesAllowed) {
  /** @type {Array<{ method: string, url: string, status: number, xCache: string | null, cacheControl: string | null }>} */
  const requestLog = [];
  const env = { BUCKET: r2.bucket, BUCKET_NAME };

  const server = http.createServer(async (req, res) => {
    try {
      const host = req.headers.host || "127.0.0.1";
      const fullUrl = `http://${host}${req.url || "/"}`;
      const method = (req.method || "GET").toUpperCase();

      const chunks = [];
      if (method !== "GET" && method !== "HEAD" && method !== "OPTIONS") {
        for await (const chunk of req) {
          chunks.push(Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk));
        }
      }
      const bodyBuf = chunks.length > 0 ? Buffer.concat(chunks) : undefined;

      // During the initial seed phase, mimic direct R2 writes from CI warmer (`warm-cache.yml`).
      if (isSeedWritesAllowed() && method === "PUT") {
        const parsed = new URL(fullUrl);
        const key = decodeURIComponent(parsed.pathname.replace(new RegExp(`^/${BUCKET_NAME}/`), ""));
        r2.putObject(key, bodyBuf ? new Uint8Array(bodyBuf) : new Uint8Array(0), {
          contentType: typeof req.headers["content-type"] === "string" ? req.headers["content-type"] : undefined,
        });
        res.writeHead(200, { ETag: '"seed-put"' });
        res.end();
        return;
      }

      const headers = new Headers();
      for (const [k, v] of Object.entries(req.headers)) {
        if (Array.isArray(v)) {
          for (const item of v) headers.append(k, item);
        } else if (v !== undefined) {
          headers.set(k, v);
        }
      }

      const webReq = new Request(fullUrl, {
        method,
        headers,
        body: bodyBuf,
      });

      const { ctx, flush } = createMockCtx();
      const webRes = await handleRequest(webReq, env, ctx, getEdgeCache());
      await flush();

      requestLog.push({
        method,
        url: req.url || "/",
        status: webRes.status,
        xCache: webRes.headers.get("X-Cache"),
        cacheControl: webRes.headers.get("Cache-Control"),
      });

      const outHeaders = {};
      for (const [k, v] of webRes.headers.entries()) {
        outHeaders[k] = v;
      }
      res.writeHead(webRes.status, outHeaders);

      if (webRes.body && method !== "HEAD") {
        Readable.fromWeb(webRes.body).pipe(res);
      } else {
        res.end();
      }
    } catch (err) {
      res.writeHead(500, { "Content-Type": "text/plain" });
      res.end(String(err));
    }
  });

  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const addr = server.address();
  assert.ok(addr && typeof addr === "object");

  return {
    endpoint: `http://127.0.0.1:${addr.port}`,
    requestLog,
    close: () => new Promise((resolve) => server.close(() => resolve())),
  };
}

/**
 * Builds an isolated HOME/XDG environment so kache never reads or mutates the host's real cache.
 */
function makeIsolatedKacheEnv(baseDir, label, endpoint, readOnly, creds) {
  const homeDir = path.join(baseDir, label);
  mkdirSync(homeDir, { recursive: true });
  const configFile = path.join(homeDir, "kache.toml");
  writeFileSync(
    configFile,
    [
      "[cache]",
      `remote_readonly = ${readOnly}`,
      "",
      "[cache.remote]",
      'type = "s3"',
      `bucket = "${BUCKET_NAME}"`,
      'region = "auto"',
      `endpoint = "${endpoint}"`,
      'prefix = "nativeview/v1"',
      "",
    ].join("\n"),
  );

  return {
    ...process.env,
    HOME: homeDir,
    XDG_CACHE_HOME: path.join(homeDir, ".cache"),
    XDG_CONFIG_HOME: path.join(homeDir, ".config"),
    KACHE_CONFIG: configFile,
    KACHE_S3_BUCKET: BUCKET_NAME,
    KACHE_S3_ENDPOINT: endpoint,
    KACHE_S3_REGION: "auto",
    KACHE_S3_PREFIX: "nativeview/v1",
    KACHE_REMOTE_READONLY: readOnly ? "1" : "0",
    AWS_ACCESS_KEY_ID: creds.accessKeyId,
    AWS_SECRET_ACCESS_KEY: creds.secretAccessKey,
    // Keep rustup/cargo reachable when HOME is isolated.
    RUSTUP_HOME: process.env.RUSTUP_HOME || path.join(process.env.HOME || "", ".rustup"),
    CARGO_HOME: process.env.CARGO_HOME || path.join(process.env.HOME || "", ".cargo"),
  };
}

test(
  "live kache 2.5.0 protocol round-trip: ListObjectsV2, real pack download, cross-client Edge HIT, and 403 write guard",
  { skip: !hasKacheBinary() ? "kache binary not found in PATH" : false },
  async () => {
    const r2 = createMockR2Bucket();
    let edge = createMockEdgeCache();
    let seedWritesAllowed = true;

    const server = await startWorkerHttpServer(
      r2,
      () => edge.cache,
      () => seedWritesAllowed,
    );
    const workDir = mkdtempSync(path.join(tmpdir(), "nv-kache-cdn-proto-"));

    try {
      mkdirSync(path.join(workDir, "src"), { recursive: true });
      writeFileSync(
        path.join(workDir, "Cargo.toml"),
        '[package]\nname = "nv_cdn_probe"\nversion = "0.1.0"\nedition = "2021"\n',
      );
      writeFileSync(path.join(workDir, "src", "lib.rs"), "pub fn probe() -> u32 { 42 }\n");

      const writerEnv = makeIsolatedKacheEnv(workDir, "writer", server.endpoint, false, {
        accessKeyId: "seed-writer",
        secretAccessKey: "seed-secret",
      });

      // 1. Compile tiny crate locally via kache and seed the mock R2 store (simulating CI warmer).
      const checkRes = await runAsync(
        "cargo",
        ["check", "--target-dir", path.join(workDir, "target-seed")],
        { cwd: workDir, env: { ...writerEnv, RUSTC_WRAPPER: "kache", KACHE_S3_BUCKET: "" } },
      );
      assert.equal(checkRes.status, 0, `cargo check failed:\n${checkRes.stderr}`);

      const pushRes = await runAsync("kache", ["sync", "--push"], {
        cwd: workDir,
        env: writerEnv,
      });
      assert.equal(pushRes.status, 0, `seed kache sync --push failed:\n${pushRes.stdout}\n${pushRes.stderr}`);

      // Switch to strictly read-only Worker mode with a fresh Edge cache.
      seedWritesAllowed = false;
      edge = createMockEdgeCache();
      server.requestLog.length = 0;

      // 2. Client A pulls into a brand-new empty local cache using dummy `public`/`public` credentials.
      const readerAEnv = makeIsolatedKacheEnv(workDir, "reader-a", server.endpoint, true, {
        accessKeyId: "public",
        secretAccessKey: "public",
      });
      const pullA = await runAsync("kache", ["sync", "--pull", "--all"], {
        cwd: workDir,
        env: readerAEnv,
      });
      assert.equal(
        pullA.status,
        0,
        `reader A kache sync --pull --all failed:\nstdout:\n${pullA.stdout}\nstderr:\n${pullA.stderr}\nlog:\n${JSON.stringify(server.requestLog, null, 2)}`,
      );
      assert.match(pullA.stderr, /Downloaded:\s+1\/1/, `expected 1 artifact downloaded:\n${pullA.stderr}`);

      const listReqA = server.requestLog.find((r) => r.method === "GET" && r.url.includes("list-type=2"));
      const packReqA = server.requestLog.find((r) => r.method === "GET" && r.url.endsWith(".tar.zst"));
      assert.ok(listReqA, `expected ListObjectsV2 request, got ${JSON.stringify(server.requestLog)}`);
      assert.ok(packReqA, `expected .tar.zst pack download, got ${JSON.stringify(server.requestLog)}`);
      assert.equal(listReqA.status, 200);
      assert.equal(listReqA.xCache, "MISS");
      assert.equal(listReqA.cacheControl, LISTING_CACHE_CONTROL);
      assert.equal(packReqA.status, 200);
      assert.equal(packReqA.xCache, "MISS");
      assert.equal(packReqA.cacheControl, IMMUTABLE_CACHE_CONTROL);

      // 3. Client B pulls into another brand-new local cache using DIFFERENT dummy credentials -> 100% Edge HIT, 0 R2 reads!
      const r2GetsBeforeB = r2.stats.gets;
      const r2ListsBeforeB = r2.stats.lists;
      const logStartB = server.requestLog.length;

      const readerBEnv = makeIsolatedKacheEnv(workDir, "reader-b", server.endpoint, true, {
        accessKeyId: "another-fork-pr",
        secretAccessKey: "different-dummy-key",
      });
      const pullB = await runAsync("kache", ["sync", "--pull", "--all"], {
        cwd: workDir,
        env: readerBEnv,
      });
      assert.equal(pullB.status, 0, `reader B pull failed:\n${pullB.stdout}\n${pullB.stderr}`);
      assert.match(pullB.stderr, /Downloaded:\s+1\/1/, `expected 1 artifact downloaded:\n${pullB.stderr}`);

      const reqsB = server.requestLog.slice(logStartB);
      assert.ok(reqsB.length >= 2, `expected list + object GET for reader B, got ${JSON.stringify(reqsB)}`);
      assert.ok(
        reqsB.every((r) => r.status === 200 && r.xCache === "HIT"),
        `every reader B request must hit Edge cache; got ${JSON.stringify(reqsB)}`,
      );
      assert.equal(r2.stats.gets, r2GetsBeforeB, "reader B must trigger 0 R2 object reads");
      assert.equal(r2.stats.lists, r2ListsBeforeB, "reader B must trigger 0 R2 list calls");

      // 4. Attempting to push a new compiled artifact against the Read-Only Worker must be rejected with 403!
      writeFileSync(path.join(workDir, "src", "lib.rs"), "pub fn probe() -> u32 { 99999 }\n");
      const checkRes2 = await runAsync(
        "cargo",
        ["check", "--target-dir", path.join(workDir, "target-seed-2")],
        { cwd: workDir, env: { ...writerEnv, RUSTC_WRAPPER: "kache", KACHE_S3_BUCKET: "" } },
      );
      assert.equal(checkRes2.status, 0, `second cargo check failed:\n${checkRes2.stderr}`);

      const logStartPush = server.requestLog.length;
      const rejectedPush = await runAsync("kache", ["sync", "--push"], {
        cwd: workDir,
        env: writerEnv,
      });
      const pushReqs = server.requestLog.slice(logStartPush);
      assert.ok(
        pushReqs.some((r) => r.method === "PUT" && r.status === 403),
        `expected PUT rejected with 403 AccessDenied; stdout=${rejectedPush.stdout} stderr=${rejectedPush.stderr} reqs=${JSON.stringify(pushReqs)}`,
      );
      assert.notEqual(
        rejectedPush.status,
        0,
        `pushing to read-only Worker must fail (stdout=${rejectedPush.stdout} stderr=${rejectedPush.stderr})`,
      );
    } finally {
      await server.close();
      rmSync(workDir, { recursive: true, force: true });
    }
  },
);
