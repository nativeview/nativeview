#!/usr/bin/env bash
# The tests of `nativeview-backend-web` and `nativeview-backend-web-runtime` that run in Chrome
# (`tests/wasm_*.rs`, and those beside the code). Needs
# `wasm-bindgen-test-runner` in the version of `wasm-bindgen` in Cargo.lock.
set -euo pipefail
cd "$(dirname "$0")/.."
export CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $PWD/scripts/wasm-browser-test-runner.mjs"
export NV_WASM_TEST_TIMEOUT_MS="${NV_WASM_TEST_TIMEOUT_MS:-300000}"
cargo test --locked -p nativeview-backend-web -p nativeview-backend-web-runtime \
  --target wasm32-unknown-unknown --lib --test 'wasm_*' --no-fail-fast "$@"
