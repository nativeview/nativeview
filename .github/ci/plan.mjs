// The job matrix of `ci.yml`: which `check-all.sh` suites share a runner, and what its setup installs.
// Prints `matrix=<json>`; `ONLY` (comma-separated ids) selects jobs. Fails when a suite of
// `scripts/check-select.sh` runs in no job, so a new suite cannot be forgotten here.
import { readFileSync } from "node:fs";

const LINUX = "ubuntu-latest";
// GitHub cancels a job that got no runner within 15 minutes. The arm64 pool often has none during US
// working hours (all jobs of 24 December 2026, on macos-15 and macos-26), the Intel pool does.
// Its four old cores need 50 minutes to compile the workspace, hence the `timeout` of those jobs.
const MACOS = "macos-15-intel";
// The iOS simulator slices the suites build are arm64 only.
const MACOS_ARM = "macos-26";
const WINDOWS = "windows-latest";

const JOBS = [
  { id: "guards", os: LINUX, suites: "ast-grep,cargo-deny,hakari,arch,scaffold", setup: "history lints dart" },
  { id: "arch-debt", os: LINUX, suites: "arch-debt", setup: "history" },
  { id: "rust-linux", os: LINUX, suites: "abi,workspace", setup: "disk" },
  { id: "rust-linux-e2e", os: LINUX, suites: "workspace-e2e", setup: "disk" },
  { id: "rust-macos", os: MACOS, suites: "workspace", setup: "", timeout: 150 },
  { id: "rust-macos-e2e", os: MACOS, suites: "workspace-e2e,skia", setup: "", timeout: 150 },
  { id: "rust-windows", os: WINDOWS, suites: "workspace,skia", setup: "" },
  { id: "rust-windows-e2e", os: WINDOWS, suites: "workspace-e2e", setup: "" },
  { id: "clippy", os: LINUX, suites: "clippy,skia,tui", setup: "disk" },
  { id: "features", os: LINUX, suites: "features,module-examples", setup: "disk" },
  { id: "web", os: LINUX, suites: "wasm,wasip2,web-e2e,docs-site,codegen-js", setup: "disk" },
  { id: "host-runtimes", os: LINUX, suites: "host-cxx,host-java,host-dart,host-ts,host-kits,android-jni", setup: "java dart" },
  { id: "native-linux", os: LINUX, suites: "qt,gtk,native-modules,os-modules", setup: "qt" },
  { id: "windows-mingw", os: LINUX, suites: "windows", setup: "mingw" },
  { id: "windows-host", os: WINDOWS, suites: "windows,native-modules", setup: "" },
  { id: "android", os: LINUX, suites: "android", setup: "java android" },
  { id: "macos-host", os: MACOS, suites: "macos,native-modules,os-modules", setup: "" },
  { id: "ios-swift", os: MACOS_ARM, suites: "ios,host-swift,swiftui", setup: "" },
  { id: "flutter", os: MACOS, suites: "flutter", setup: "flutter" },
];

// Measured nightly by `benchmarks.yml` instead; Clippy type-checks the benches here.
const ELSEWHERE = ["bench"];

function fail(message) {
  console.error(`error: ${message}`);
  process.exit(1);
}

const select = readFileSync(new URL("../../scripts/check-select.sh", import.meta.url), "utf8");
const known = /^SUITE_IDS="([^"]+)"/m.exec(select)?.[1].split(" ") ?? fail("no SUITE_IDS in check-select.sh");
const planned = new Set([...ELSEWHERE, ...JOBS.flatMap((job) => job.suites.split(","))]);
const missing = known.filter((id) => !planned.has(id));
if (missing.length > 0) fail(`suites in no CI job: ${missing.join(", ")}`);
const unknown = [...planned].filter((id) => !known.includes(id));
if (unknown.length > 0) fail(`unknown suites: ${unknown.join(", ")}`);

const only = (process.env.ONLY ?? "").split(",").map((id) => id.trim()).filter(Boolean);
for (const id of only) if (!JOBS.some((job) => job.id === id)) fail(`unknown job '${id}' (known: ${JOBS.map((job) => job.id).join(", ")})`);
const include = only.length > 0 ? JOBS.filter((job) => only.includes(job.id)) : JOBS;
console.log(`matrix=${JSON.stringify({ include: include.map((job) => ({ timeout: 90, ...job })) })}`);
