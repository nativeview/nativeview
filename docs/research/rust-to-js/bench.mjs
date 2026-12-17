// Execution throughput of the same Rust kernel (./kernel) as native WASM, wasm2js and polywasm.
// cargo build --release --target wasm32-unknown-unknown --manifest-path kernel/Cargo.toml
// wasm-opt <F> kernel.wasm -O3 --llvm-nontrapping-fptoint-lowering --signext-lowering -o low.wasm
// wasm2js --enable-bulk-memory --enable-bulk-memory-opt low.wasm -O3 -o kernel.js
// node bench.mjs native|w2js|poly <kernel.wasm> <kernel.js>   (add --jitless to node for w2js/poly)
import fs from "node:fs";
import { pathToFileURL } from "node:url";
const [mode, wasmPath, jsPath] = process.argv.slice(2);
const bytes = fs.readFileSync(wasmPath);
const t0 = performance.now();
const ex =
  mode === "native" ? (await WebAssembly.instantiate(bytes, {})).instance.exports
  : mode === "w2js" ? await import(pathToFileURL(jsPath).href)
  : (await (await import("polywasm")).WebAssembly.instantiate(bytes, {})).instance.exports;
const out = { mode, loadMs: +(performance.now() - t0).toFixed(1) };
for (const [k, n] of Object.entries({ k_i32: 2000, k_i64: 300000, k_str: 30000, k_f64: 300000 })) {
  ex[k](10);
  const t = performance.now(), r = ex[k](n) >>> 0;
  out[k] = [+(performance.now() - t).toFixed(1), r];
}
console.log(JSON.stringify(out));
