#!/usr/bin/env node
/**
 * Deterministic manifest, config, and built-ESM runtime verification for the
 * three publishable host kits: `hosts/web-kit`, `hosts/rn-kit`, and
 * `hosts/nitro-ui-kit`.
 *
 * Usage:
 *   node scripts/lib/verify-host-kits.mjs --repo <repo_root> --work <staged_work_root>
 */

import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

function parseArgs(argv) {
  let repoRoot = "";
  let workRoot = "";
  for (let i = 0; i < argv.length; i += 1) {
    if (argv[i] === "--repo" && i + 1 < argv.length) {
      repoRoot = path.resolve(argv[++i]);
    } else if (argv[i] === "--work" && i + 1 < argv.length) {
      workRoot = path.resolve(argv[++i]);
    } else {
      throw new Error(`unknown argument: ${argv[i]}`);
    }
  }
  if (!repoRoot || !workRoot) {
    throw new Error("usage: verify-host-kits.mjs --repo <repo_root> --work <work_root>");
  }
  return { repoRoot, workRoot };
}

function readJson(filePath) {
  return JSON.parse(fs.readFileSync(filePath, "utf8"));
}

function assertExists(filePath, label) {
  assert.ok(fs.existsSync(filePath), `missing ${label}: ${filePath}`);
}

function assertContains(text, needle, label) {
  assert.ok(text.includes(needle), `${label}: expected to contain ${JSON.stringify(needle)}`);
}

async function verifyPackageManifests(repoRoot, workRoot) {
  const hostPkg = readJson(path.join(repoRoot, "packages/core/host-ts/package.json"));
  const expectedVersion = hostPkg.version;
  assert.ok(typeof expectedVersion === "string" && expectedVersion.length > 0, "host-ts version must be non-empty");

  const kits = [
    {
      dir: "web-kit",
      name: "@nativeview/web",
      requiredStaticFiles: ["README.md"],
    },
    {
      dir: "rn-kit",
      name: "@nativeview/rn",
      requiredStaticFiles: ["android", "react-native.config.js", "NativeViewReactNative.podspec", "README.md"],
    },
    {
      dir: "nitro-ui-kit",
      name: "@nativeview/nitro-ui",
      requiredStaticFiles: ["src/specs", "android", "nitro.json", "Package.swift", "README.md"],
    },
  ];

  const versions = new Map();
  for (const kit of kits) {
    const kitRepoDir = path.join(repoRoot, "hosts", kit.dir);
    const kitWorkDir = path.join(workRoot, "hosts", kit.dir);
    const pkg = readJson(path.join(kitRepoDir, "package.json"));

    assert.equal(pkg.name, kit.name, `${kit.dir}: unexpected package name`);
    assert.equal(pkg.version, expectedVersion, `${kit.dir}: version must match @nativeview/host (${expectedVersion})`);
    assert.equal(pkg.type, "module", `${kit.dir}: package.json must set "type": "module"`);
    assert.equal(pkg.main, "./dist/index.js", `${kit.dir}: main must point to ./dist/index.js`);
    assert.equal(pkg.types, "./dist/index.d.ts", `${kit.dir}: types must point to ./dist/index.d.ts`);
    assert.equal(pkg.exports?.["."]?.import, "./dist/index.js", `${kit.dir}: exports["."].import mismatch`);
    assert.equal(pkg.exports?.["."]?.types, "./dist/index.d.ts", `${kit.dir}: exports["."].types mismatch`);
    assert.equal(
      pkg.dependencies?.["@nativeview/host"],
      expectedVersion,
      `${kit.dir}: @nativeview/host dependency version must match ${expectedVersion}`,
    );
    assert.ok(typeof pkg.scripts?.build === "string" && pkg.scripts.build.includes("tsc"), `${kit.dir}: missing build script`);
    assert.ok(typeof pkg.scripts?.typecheck === "string" && pkg.scripts.typecheck.includes("tsc"), `${kit.dir}: missing typecheck script`);
    assert.ok(Array.isArray(pkg.files) && pkg.files.includes("dist"), `${kit.dir}: files must include dist`);

    for (const rel of kit.requiredStaticFiles) {
      assert.ok(pkg.files.includes(rel), `${kit.dir}: package.json files must include ${rel}`);
      assertExists(path.join(kitRepoDir, rel), `${kit.dir}/${rel}`);
    }

    assertExists(path.join(kitWorkDir, "dist/index.js"), `${kit.dir} built dist/index.js`);
    assertExists(path.join(kitWorkDir, "dist/index.d.ts"), `${kit.dir} built dist/index.d.ts`);
    versions.set(kit.dir, pkg.version);
  }
  return { expectedVersion, versions };
}

async function verifyBuiltEsmOutputs(workRoot, expectedVersion) {
  // 1. @nativeview/web: re-exports @nativeview/host codecs and Key64.
  const webMod = await import(pathToFileURL(path.join(workRoot, "hosts/web-kit/dist/index.js")).href);
  assert.equal(typeof webMod.BinWriter, "function", "web-kit must export BinWriter");
  assert.equal(typeof webMod.BinReader, "function", "web-kit must export BinReader");
  assert.equal(typeof webMod.Key64, "function", "web-kit must export Key64");

  const key = webMod.Key64.of("nv.visual");
  assert.ok(key && typeof key.lo === "number" && typeof key.hi === "number", "Key64.of must return a 64-bit key");

  const writer = new webMod.BinWriter();
  const mapMark = writer.beginMap(2);
  writer.writeMapKey("kit");
  writer.writeStr("web");
  writer.writeMapKey("count");
  writer.writeI64(42n);
  writer.end(mapMark);
  const bytes = writer.bytes;

  const reader = new webMod.BinReader(bytes);
  assert.equal(reader.beginMap(), 2, "web-kit BinReader map count");
  assert.equal(reader.readMapKey(), "kit");
  assert.equal(reader.readStr(), "web");
  assert.equal(reader.readMapKey(), "count");
  assert.equal(reader.readI64(), 42n);
  reader.requireEnd();

  // 2. @nativeview/rn: version constant matches package.json.
  const rnMod = await import(pathToFileURL(path.join(workRoot, "hosts/rn-kit/dist/index.js")).href);
  assert.equal(
    rnMod.NV_REACT_NATIVE_KIT_VERSION,
    expectedVersion,
    "rn-kit NV_REACT_NATIVE_KIT_VERSION must match package.json version",
  );

  // 3. @nativeview/nitro-ui: version + NitroUI 0.6.1 SDK constants & nitro-links helper.
  const nitroMod = await import(pathToFileURL(path.join(workRoot, "hosts/nitro-ui-kit/dist/index.js")).href);
  assert.equal(
    nitroMod.NV_NITRO_UI_KIT_VERSION,
    expectedVersion,
    "nitro-ui-kit NV_NITRO_UI_KIT_VERSION must match package.json version",
  );
  assert.equal(
    nitroMod.NV_NITRO_UI_SDK_VERSION,
    "0.6.1",
    "nitro-ui-kit NV_NITRO_UI_SDK_VERSION must target margelo/nitro-ui 0.6.1",
  );
  assert.equal(typeof nitroMod.openNitroLink, "function", "nitro-ui-kit must export openNitroLink");
  const openedUrls = [];
  const fakeLinks = { openURL: async (url) => { openedUrls.push(url); } };
  assert.equal(await nitroMod.openNitroLink(fakeLinks, "https://nativeview.org/docs"), true);
  assert.equal(await nitroMod.openNitroLink(fakeLinks, "   "), false);
  assert.equal(await nitroMod.openNitroLink(fakeLinks, "not-a-scheme"), false);
  assert.deepEqual(openedUrls, ["https://nativeview.org/docs"], "openNitroLink must forward valid URLs to Linking.openURL");
  const failingLinks = { openURL: async () => { throw new Error("unhandled scheme"); } };
  assert.equal(await nitroMod.openNitroLink(failingLinks, "nv-unhandled://open"), false, "openNitroLink must catch openURL rejections and return false");
}

async function verifyRnKitNativeManifests(repoRoot) {
  const rnDir = path.join(repoRoot, "hosts/rn-kit");

  const rnConfigMod = await import(pathToFileURL(path.join(rnDir, "react-native.config.js")).href);
  const rnConfig = rnConfigMod.default;
  assert.equal(rnConfig?.dependency?.platforms?.ios?.podspecPath, "NativeViewReactNative.podspec");
  assert.equal(rnConfig?.dependency?.platforms?.android?.sourceDir, "./android");

  const podspec = fs.readFileSync(path.join(rnDir, "NativeViewReactNative.podspec"), "utf8");
  assertContains(podspec, 's.name         = "NativeViewReactNative"', "rn-kit podspec");
  assertContains(podspec, "ios/nv-host/apple/{component,scene,uikit}/*.{h,m,mm}", "rn-kit podspec apple sources");
  assertContains(podspec, 's.vendored_frameworks = "ios/NvRuntime.xcframework"', "rn-kit podspec xcframework");

  const gradle = fs.readFileSync(path.join(rnDir, "android/build.gradle"), "utf8");
  assertContains(gradle, 'apply plugin: "com.android.library"', "rn-kit android/build.gradle");
  assertContains(gradle, 'namespace "io.github.nativeview.react_native"', "rn-kit android/build.gradle");
  for (const artifact of [
    "io.github.nativeview:nativeview-host-java:",
    "io.github.nativeview:nativeview-backend-android:",
    "io.github.nativeview:nativeview-android-runtime:",
  ]) {
    assertContains(gradle, artifact, "rn-kit android/build.gradle");
  }
  for (const rel of ["packages/core/host-java/src/main/java", "packages/backends/android/src/main/java"]) {
    assertContains(gradle, rel, "rn-kit android/build.gradle");
    assertExists(path.join(repoRoot, rel), `rn-kit localDev source dir ${rel}`);
  }
}

function verifyNitroKitNativeManifests(repoRoot) {
  const nitroDir = path.join(repoRoot, "hosts/nitro-ui-kit");

  const nitroPkg = readJson(path.join(nitroDir, "package.json"));
  assert.equal(
    nitroPkg.peerDependencies?.["nitro-ui-renderer"],
    ">=0.6.1",
    "nitro-ui-kit peerDependencies.nitro-ui-renderer must be >=0.6.1",
  );
  assert.equal(
    nitroPkg.peerDependencies?.["nitro-links"],
    ">=0.6.1",
    "nitro-ui-kit peerDependencies.nitro-links must be >=0.6.1",
  );
  assert.ok(
    typeof nitroPkg.devDependencies?.typescript === "string" && nitroPkg.devDependencies.typescript.length > 0,
    "nitro-ui-kit package.json must declare typescript in devDependencies for standalone builds",
  );
  const examplePkg = readJson(path.join(nitroDir, "example/package.json"));
  for (const dep of ["nitro-ui-cli", "nitro-ui-core", "nitro-ui-renderer", "nitro-links"]) {
    assert.equal(
      examplePkg.dependencies?.[dep],
      "0.6.1",
      `nitro-ui-kit example dependency ${dep} must be pinned to 0.6.1`,
    );
  }
  for (const plat of ["ios", "android"]) {
    const cfg = readJson(path.join(nitroDir, `example/${plat}/nitro-ui.json`));
    assert.equal(cfg.sdkVersion, "0.6.1", `nitro-ui-kit example/${plat}/nitro-ui.json sdkVersion must be 0.6.1`);
  }

  const nitroJson = readJson(path.join(nitroDir, "nitro.json"));
  assert.equal(nitroJson.environment, "bare", "nitro.json environment must be bare");
  assert.deepEqual(nitroJson.cxxNamespace, ["nv", "kit"], "nitro.json cxxNamespace");
  assert.equal(nitroJson.apple?.moduleName, "NativeViewHost", "nitro.json apple.moduleName");
  assert.deepEqual(nitroJson.android?.namespace, ["nv", "kit"], "nitro.json android.namespace");
  assert.equal(nitroJson.android?.cxxLibName, "NativeViewHost", "nitro.json android.cxxLibName");

  assertExists(path.join(nitroDir, "src/specs/NvRuntimeKit.nitro.ts"), "nitro-ui-kit spec");

  const pkgSwift = fs.readFileSync(path.join(nitroDir, "Package.swift"), "utf8");
  assertContains(pkgSwift, '.binaryTarget(name: "NvRuntime"', "nitro-ui-kit Package.swift");
  assertContains(pkgSwift, 'name: "NativeViewHost"', "nitro-ui-kit Package.swift");
  assertContains(pkgSwift, 'name: "NativeViewAppleHost"', "nitro-ui-kit Package.swift");

  const gradle = fs.readFileSync(path.join(nitroDir, "android/build.gradle"), "utf8");
  for (const artifact of [
    "io.github.nativeview:nativeview-host-java:",
    "io.github.nativeview:nativeview-backend-android:",
    "io.github.nativeview:nativeview-android-runtime:",
  ]) {
    assertContains(gradle, artifact, "nitro-ui-kit android/build.gradle");
  }
  for (const rel of ["packages/core/host-java/src/main/java", "packages/backends/android/src/main/java"]) {
    assertContains(gradle, rel, "nitro-ui-kit android/build.gradle");
    assertExists(path.join(repoRoot, rel), `nitro-ui-kit localDev source dir ${rel}`);
  }
}

async function main() {
  const { repoRoot, workRoot } = parseArgs(process.argv.slice(2));
  const { expectedVersion } = await verifyPackageManifests(repoRoot, workRoot);
  await verifyBuiltEsmOutputs(workRoot, expectedVersion);
  await verifyRnKitNativeManifests(repoRoot);
  verifyNitroKitNativeManifests(repoRoot);
  console.log(`host-kits verified: web-kit, rn-kit, nitro-ui-kit (version ${expectedVersion})`);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
