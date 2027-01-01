// Link the fixture to the same locked workspace artifacts as an application.
// The backend itself stays independent of gesture plugins and the framework.
import { execFileSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";

const target = "wasm32-unknown-unknown";
export const output = resolve("target", target, "debug", "web-contacts");
const packages = ["nativeview-backend-web-runtime", "nativeview-gestures-web", "nativeview-primitives"];
const deps = [...packages, "nativeview-backend-web", "nativeview-reactive", "nativeview-style", "nativeview-tables",
  "nativeview-view", "wasm-bindgen"].map(name => name.replaceAll("-", "_"));

export function build() {
  const cargo = execFileSync("cargo", [
    "build", "--locked", "--target", target, "--message-format=json-render-diagnostics",
    ...packages.flatMap(name => ["-p", name]),
  ], { encoding: "utf8", maxBuffer: 16 << 20 });
  const paths = new Set();
  const args = ["--edition=2024", "--crate-type=cdylib", "--target", target, "-Cstrip=debuginfo"];
  for (const line of cargo.split("\n")) {
    if (!line.startsWith("{")) continue;
    const artifact = JSON.parse(line);
    if (artifact.reason !== "compiler-artifact") continue;
    for (const file of artifact.filenames) {
      if (artifact.target.kind.includes("proc-macro")) paths.add(dirname(file));
      if (!file.includes(target) || !/\.r(lib|meta)$/.test(file)) continue;
      paths.add(dirname(file));
      const name = artifact.target.name;
      if (deps.includes(name)) args.push("--extern", name + "=" + file);
    }
  }
  for (const path of paths) args.push("-L", "dependency=" + path);
  mkdirSync(output, { recursive: true });
  const wasm = join(output, "board.wasm");
  execFileSync("rustc", [...args, join(import.meta.dirname, "board.rs"), "-o", wasm], {
    stdio: "inherit",
    env: { ...process.env, CARGO_PKG_NAME: "board", CARGO_PKG_VERSION: "0.0.0", CARGO_MANIFEST_DIR: import.meta.dirname },
  });
  execFileSync("wasm-bindgen", [wasm, "--target", "web", "--out-dir", output]);
}
