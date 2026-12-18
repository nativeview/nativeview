import { NvServiceRegistry } from '@nativeview/host';
import {
  HapticsClient,
  HapticStyle,
  ImpactStyle,
  InteractionHaptic,
  NotificationHaptic,
  type HapticsProvider,
} from '../../js/index.ts';

function main(): void {
  const log: string[] = [];
  const provider: HapticsProvider = {
    impact: (style) => { log.push(`impact:${style}`); },
    notification: (kind) => { log.push(`notification:${kind}`); },
    selection: () => { log.push('selection'); },
    interaction: (kind) => { log.push(`interaction:${kind}`); },
    prepare: (style) => { log.push(`prepare:${style}`); },
  };
  // In a browser app, call `registerBrowserHapticsProvider()` at startup instead.
  NvServiceRegistry.registerProvider(HapticsClient.SERVICE_ID, provider);

  // #region quickstart
  const haptics = new HapticsClient();

  haptics.prepare(HapticStyle.ImpactMedium);
  haptics.impact(ImpactStyle.Medium);
  haptics.notification(NotificationHaptic.Success);
  haptics.selection();
  haptics.interaction(InteractionHaptic.ToggleOn);
  // #endregion quickstart

  if (log.length !== 5) throw new Error(`expected 5 haptic triggers, got ${log.length}`);
  console.log(`TypeScript HapticsClient example passed (${log.length} events)`);
}

main();
