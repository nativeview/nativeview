import { NetworkClient } from '../../web/ts/network_hybrid.generated.js';

export async function checkAccess(): Promise<boolean> {
  // #region check
  const route = new NetworkClient().status();
  const download = route.online && !route.constrained && !route.metered && !route.expensive;
  // #endregion check
  return download;
}
