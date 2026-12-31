import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const src = fs.readFileSync(path.resolve(__dirname, "../src/wasm/view_host.rs"), "utf8");
const match = src.match(/inline_js = r#"([\s\S]*?)"#/);
assert.ok(match, "expected inline_js block in view_host.rs");

const modUrl = `data:text/javascript;base64,${Buffer.from(match[1], "utf8").toString("base64")}`;
const { nvIsSplitChunkLoaded } = await import(modUrl);

function withGlobals(patch, fn) {
  const keys = ["document", "__nvWebEngine", "__rt"];
  const prev = Object.fromEntries(keys.map((k) => [k, [k in globalThis, globalThis[k]]]));
  for (const [k, v] of Object.entries(patch)) {
    if (v === undefined) delete globalThis[k];
    else globalThis[k] = v;
  }
  try {
    fn();
  } finally {
    for (const k of keys) {
      const [had, val] = prev[k];
      if (had) globalThis[k] = val;
      else delete globalThis[k];
    }
  }
}

test("nvIsSplitChunkLoaded fails closed in split JS mode when __rt or __nv_split_table is missing", () => {
  const splitHost = { isChunkLoaded: (id) => id === "pg_bento" };

  // Unsplit build (no host.isChunkLoaded): returns true.
  withGlobals({ document: { __nvHost: {} }, __nvWebEngine: "js", __rt: undefined }, () => {
    assert.equal(nvIsSplitChunkLoaded("__nvHost", "pg_bento"), true);
  });

  // WASM split build: defers to host.isChunkLoaded.
  withGlobals({ document: { __nvHost: splitHost }, __nvWebEngine: "wasm", __rt: undefined }, () => {
    assert.equal(nvIsSplitChunkLoaded("__nvHost", "pg_bento"), true);
    assert.equal(nvIsSplitChunkLoaded("__nvHost", "other"), false);
  });

  // JS split build: fails CLOSED if __rt is undefined, __nv_split_table is undefined, or entry isn't a function.
  withGlobals({ document: { __nvHost: splitHost }, __nvWebEngine: "js", __rt: undefined }, () => {
    assert.equal(nvIsSplitChunkLoaded("__nvHost", "pg_bento"), false);
  });
  withGlobals({ document: { __nvHost: splitHost }, __nvWebEngine: "js", __rt: {} }, () => {
    assert.equal(nvIsSplitChunkLoaded("__nvHost", "pg_bento"), false);
  });
  withGlobals(
    { document: { __nvHost: splitHost }, __nvWebEngine: "js", __rt: { __nv_split_table: { pg_bento: null } } },
    () => {
      assert.equal(nvIsSplitChunkLoaded("__nvHost", "pg_bento"), false);
    },
  );
  withGlobals(
    { document: { __nvHost: splitHost }, __nvWebEngine: "js", __rt: { __nv_split_table: { pg_bento: () => {} } } },
    () => {
      assert.equal(nvIsSplitChunkLoaded("__nvHost", "pg_bento"), true);
      assert.equal(nvIsSplitChunkLoaded("__nvHost", "other"), false);
    },
  );
});
