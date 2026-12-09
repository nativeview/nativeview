# shellcheck shell=bash
# Publishable host kit (`hosts/{web-kit,rn-kit,nitro-ui-kit}`) verification suite
# for `scripts/check-all.sh`.

# Runs `tsc` without network when available (`PATH`, local `node_modules`, or warm npm cache),
# falling back to `npx -y -p typescript@5.9 tsc` when online/CI.
host_kits_tsc() {
  if command -v tsc >/dev/null 2>&1; then
    tsc "$@"
  elif npx --no-install tsc --version >/dev/null 2>&1; then
    npx --no-install tsc "$@"
  elif npx --offline -y -p typescript@5.9 tsc --version >/dev/null 2>&1; then
    npx --offline -y -p typescript@5.9 tsc "$@"
  else
    npx -y -p typescript@5.9 tsc "$@"
  fi
}

suite_host_kits() {
  local work="$BUILD_ROOT/host-kits-work"
  rm -rf "$work"
  mkdir -p "$work/packages/core/host-ts" "$work/hosts/web-kit" "$work/hosts/rn-kit" "$work/hosts/nitro-ui-kit"

  # Stage host-ts and the 3 host kits into `$BUILD_ROOT` so `tsc` builds never dirty the worktree.
  (cd "$REPO_ROOT/packages/core/host-ts" && tar cf - --exclude dist --exclude node_modules .) \
    | (cd "$work/packages/core/host-ts" && tar xf -)

  local kit
  for kit in web-kit rn-kit nitro-ui-kit; do
    (cd "$REPO_ROOT/hosts/$kit" && tar cf - \
      --exclude dist \
      --exclude node_modules \
      --exclude example \
      --exclude nitrogen \
      --exclude ios/nv-host \
      --exclude ios/NvRuntime.xcframework \
      --exclude android/nv-host \
      --exclude .build \
      .) | (cd "$work/hosts/$kit" && tar xf -)
  done

  # 1. Build `@nativeview/host` declarations + JS once into the staged tree.
  host_kits_tsc -p "$work/packages/core/host-ts/tsconfig.build.json"

  # 2. Typecheck (`--noEmit`) and emit (`tsconfig.build.json`) all three kits.
  for kit in web-kit rn-kit nitro-ui-kit; do
    host_kits_tsc --noEmit -p "$work/hosts/$kit/tsconfig.json"
    host_kits_tsc -p "$work/hosts/$kit/tsconfig.build.json"
  done

  # Link staged `@nativeview/host` for Node ESM import verification of built `web-kit/dist/index.js`.
  mkdir -p "$work/hosts/web-kit/node_modules/@nativeview"
  ln -s "$work/packages/core/host-ts" "$work/hosts/web-kit/node_modules/@nativeview/host"

  # 3. Deterministic manifest, version-parity, Gradle/Podspec/nitro.json, and ESM runtime smoke checks.
  node "$REPO_ROOT/scripts/lib/verify-host-kits.mjs" --repo "$REPO_ROOT" --work "$work"

  # 4. Script & native manifest syntax checks (offline, zero emulator/simulator required).
  node --check "$REPO_ROOT/hosts/web-kit/e2e/run.mjs"
  node --check "$REPO_ROOT/hosts/rn-kit/react-native.config.js"
  bash -n "$REPO_ROOT/hosts/rn-kit/e2e/run.sh"
  bash -n "$REPO_ROOT/hosts/nitro-ui-kit/e2e/run.sh"

  if command -v ruby >/dev/null 2>&1; then
    ruby -c "$REPO_ROOT/hosts/rn-kit/NativeViewReactNative.podspec" >/dev/null
  fi
  if command -v swiftc >/dev/null 2>&1; then
    swiftc -parse "$REPO_ROOT/hosts/nitro-ui-kit/Package.swift"
  fi
}
