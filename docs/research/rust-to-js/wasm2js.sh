#!/usr/bin/env bash
# Turns a wasm-bindgen app into a WebAssembly-free JS module (Binaryen wasm2js) plus a
# `globalThis.WebAssembly` shim that lets the unmodified `--target web` glue instantiate it.
#
#   CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS="-C target-cpu=mvp" cargo rustc ... --target wasm32-unknown-unknown
#   docs/research/rust-to-js/wasm2js.sh <app.wasm> <out-dir> <out-name>
#
# Needs wasm-tools, wasm-bindgen, wasm-opt + wasm2js (binaryen >= 133), node, npx esbuild.
set -euo pipefail
in=$1 out=$2 name=$3
mkdir -p "$out"
# 1. The precompiled std still declares `reference-types` in `target_features`, which makes
#    wasm-bindgen pick externref (and a second table wasm2js rejects). Drop the section so it
#    uses its JS heap slab instead.
wasm-tools strip "$in" -d target_features -o "$out/in.wasm"
wasm-bindgen --target web --no-typescript --out-dir "$out" --out-name "$name" "$out/in.wasm"
# 2. Lower post-MVP ops wasm2js cannot express. Keep memory.copy/fill: wasm2js emits
#    copyWithin/fill for them when bulk memory is enabled.
F="--enable-bulk-memory --enable-bulk-memory-opt --enable-nontrapping-float-to-int --enable-sign-ext --enable-mutable-globals --enable-multivalue --enable-reference-types"
wasm-opt $F "$out/${name}_bg.wasm" -Oz --llvm-nontrapping-fptoint-lowering --signext-lowering -o "$out/low.wasm"
wasm-tools strip -a "$out/low.wasm" -o "$out/low.wasm"
# 3. wasm2js cannot import one field name from two modules (`nvHostModule` from two snippets):
#    rename every import to i.f<k> and keep the mapping for the shim.
wasm-tools print "$out/low.wasm" > "$out/low.wat"
node - "$out" <<'JS'
const fs = require("node:fs");
const out = process.argv[2];
const map = [];
const wat = fs.readFileSync(`${out}/low.wat`, "utf8").replace(/\(import "([^"]*)" "([^"]*)"/g, (_, m, n) => {
  map.push([m, n]);
  return `(import "i" "f${map.length - 1}"`;
});
fs.writeFileSync(`${out}/ren.wat`, wat);
fs.writeFileSync(`${out}/importmap.json`, JSON.stringify(map));
JS
wasm-tools parse "$out/ren.wat" -o "$out/ren.wasm"
wasm2js --enable-bulk-memory --enable-bulk-memory-opt "$out/ren.wasm" -O3 -o "$out/app.js"
# 4. Make the module a factory and give memory.grow real-WASM semantics: the old ArrayBuffer
#    must detach, or wasm-bindgen keeps writing through a stale cached Uint8Array.
node - "$out" <<'JS'
const fs = require("node:fs");
const out = process.argv[2];
let s = fs.readFileSync(`${out}/app.js`, "utf8").replace("import * as i from 'i';", "");
s = s.replace(/var retasmFunc = asmFunc\(\{\s*"i": i,\s*\}\);/, 'export function make(i){ return asmFunc({"i": i}); }');
s = s.replace(/^export var \w+ = retasmFunc\.\w+;\n/gm, "");
const grow = "var newBuffer = new ArrayBuffer(newPages << 16);\n   var newHEAP8 = new Int8Array(newBuffer);\n   newHEAP8.set(HEAP8);";
if (s.split(grow).length !== 2) throw new Error("wasm2js memory.grow shape changed");
s = s.replace(grow, "var newBuffer = buffer.transfer(newPages << 16);");
fs.writeFileSync(`${out}/factory.js`, s);
const map = fs.readFileSync(`${out}/importmap.json`, "utf8");
fs.writeFileSync(`${out}/shim.js`, `import { make } from "./factory.min.js";
const MAP = ${map};
class Module {}
class Memory {}
class Table {}
class Instance { constructor(_m, imports) { const flat = {}; MAP.forEach(([m, n], k) => { flat["f" + k] = imports[m][n]; }); this.exports = make(flat); } }
globalThis.WebAssembly = { Module, Instance, Memory, Table,
  async instantiate(src, imports) { const instance = new Instance(null, imports); return src instanceof Module ? instance : { instance, module: new Module() }; } };
`);
JS
npx --yes esbuild@0.24 "$out/factory.js" --minify --format=esm --log-level=error --outfile="$out/factory.min.js"
for f in "${name}_bg.wasm" factory.min.js; do
  printf '%-24s raw %10d  br %9d\n' "$f" "$(wc -c <"$out/$f")" "$(brotli -c -q 11 "$out/$f" | wc -c)"
done
