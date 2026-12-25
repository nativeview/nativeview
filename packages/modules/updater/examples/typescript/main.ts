import { ApplyMode, UpdaterManager } from '@nativeview/updater';

// #region quickstart
async function runUpdateCycle(updater: UpdaterManager): Promise<void> {
  // Confirm the current release booted cleanly.
  updater.markHealthy();

  const update = await updater.check({
    channel: 'stable',
    includeOta: true,
    includeNative: true,
  });
  if (!update) return;

  await updater.download(update.updateId);
  await updater.apply(update.updateId, ApplyMode.OnNextRestart);
}
// #endregion quickstart

// #region events
function watchUpdateEvents(updater: UpdaterManager): () => void {
  return updater.subscribe({
    onProgress: (p) => {
      console.log(`Downloading ${p.updateId}: ${p.bytesDownloaded} bytes`);
    },
    onStateChange: (event) => {
      console.log(`Updater phase: ${event.phase}`);
    },
    onRolledBack: (slot, reason) => {
      console.warn(`Rolled back to ${slot.slotName}: ${reason}`);
    },
  });
}
// #endregion events
