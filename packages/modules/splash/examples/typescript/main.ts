import { NvServiceRegistry } from '@nativeview/host';
import { NvSplashPolicy, SplashClient, SplashExitKind, SplashState, type SplashProvider } from '../../js/index.ts';

function runQuickstart(): SplashState {
  // #region quickstart
  const splash = new SplashClient();
  splash.preventAutoHide();
  if (splash.metrics().visible) {
    splash.hide({ kind: SplashExitKind.Fade, durationMs: NvSplashPolicy.defaultExitDurationMs, scaleX1000: 1000 });
  }
  const state = splash.state();
  // #endregion quickstart
  return state;
}

let currentState: SplashState = SplashState.Visible;
let prevented = false;
const provider: SplashProvider = {
  preventAutoHide() {
    prevented = true;
  },
  hide() {
    currentState = SplashState.Hidden;
  },
  state() {
    return currentState;
  },
  metrics() {
    return {
      visible: currentState !== SplashState.Hidden,
      hasIconRect: false,
      iconX: 0,
      iconY: 0,
      iconWidth: 0,
      iconHeight: 0,
      viewportWidth: 800,
      viewportHeight: 600,
    };
  },
};

NvServiceRegistry.registerProvider(SplashClient.SERVICE_ID, provider);
try {
  const state = runQuickstart();
  if (!prevented || state !== SplashState.Hidden) {
    throw new Error(`expected prevented + Hidden, got prevented=${prevented} state=${state}`);
  }
  console.log(`TypeScript SplashClient example passed: ${state}`);
} finally {
  NvServiceRegistry.clear();
}
