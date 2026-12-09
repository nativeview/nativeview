#!/usr/bin/env node
/**
 * Real Live 3-Tier Chrome CDP + Native QUIC E2E Suite for Aether Studio (`nativeview-sync` Slice 4).
 *
 * Drives ALL THREE TIERS simultaneously in ONE live `studio-sync-server` Room:
 * - Tier 1 (Tab 1 & Tab 2): Real Headless Chrome WASM Studio (`nativeview-sync-web`) over TLS WSS.
 * - Tier 2 (Native Rust): Real `WireSyncTransport` peer over QUIC (`studio-sync-server --native-peer`).
 * - Tier 3 (Tab 3): Real Headless Chrome tab with JavaScript DISABLED via CDP
 *   (`Emulation.setScriptExecutionDisabled({ value: true })`) streaming HTTP/2 Declarative Shadow DOM
 *   `<slot>` updates and submitting 0-JS `<form method="POST" target="nv-sink">` (`204 No Content`).
 *
 * Usage:
 *   node examples/studio-workspace/e2e/sync_three_tier.mjs [--rebuild] [--screenshot-dir <dir>]
 */

import {
  computeSpkiPinFromCertHex,
  ensureBuilt,
  findChromeBinary,
  launchChrome,
  parseArgs,
} from "./sync/cdp.mjs";
import { startNativeQuicPeer, startStudioSyncServer } from "./sync/drivers.mjs";
import { runConvergenceAndCursorSuites } from "./sync/convergence.mjs";
import { runFormSecurityAndResilienceSuites } from "./sync/resilience.mjs";

async function main() {
  const { rebuild, screenshotDir } = parseArgs(process.argv.slice(2));
  const chromeBin = findChromeBinary();
  ensureBuilt(rebuild);
  const runT0 = Date.now();
  const dt = () => `+${((Date.now() - runT0) / 1000).toFixed(2)}s`;

  console.log(`==> [${dt()}] Launching studio-sync-server + Headless Chrome (${chromeBin})...`);
  const server = await startStudioSyncServer();
  const { HTTP_ORIGIN, HTTPS_ORIGIN, LIVE_DSD_URL, WSS_URL } = server.info;
  const studioOrigin = HTTP_ORIGIN || HTTPS_ORIGIN;
  console.log(`    Studio Origin  : ${studioOrigin}`);
  console.log(`    HTTPS/2 Origin : ${HTTPS_ORIGIN}`);
  console.log(`    0-JS Live DSD  : ${LIVE_DSD_URL}`);
  console.log(`    WSS Sync Wire  : ${WSS_URL}`);
  console.log(`    QUIC Port      : ${server.info.QUIC_PORT}`);

  const nativePeer = await startNativeQuicPeer(server.info);
  const httpsSpki = computeSpkiPinFromCertHex(server.info.HTTPS_CERT_DER_HEX);
  const chrome = await launchChrome(chromeBin, [httpsSpki]);

  try {
    const { tab1, tab2, tab3, tab3Tracking } = await runConvergenceAndCursorSuites({
      chrome,
      server,
      nativePeer,
      studioOrigin,
      screenshotDir,
      dt,
    });

    await runFormSecurityAndResilienceSuites({
      chrome,
      server,
      nativePeer,
      studioOrigin,
      tab1,
      tab2,
      tab3,
      tab3Tracking,
      dt,
    });

    console.log("\nALL 6 THREE-TIER STUDIO SYNC E2E SUITES PASSED!");
  } finally {
    await nativePeer.stop();
    await chrome.stop();
    server.stop();
  }
}

main().catch((err) => {
  console.error(`\n[studio-sync-3tier-e2e] FAILED: ${err.stack || err}`);
  process.exit(1);
});
