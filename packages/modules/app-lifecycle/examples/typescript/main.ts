import { AppLifecycleClient } from '../../web/ts/app_lifecycle_hybrid.generated.js';

// #region state
const client = new AppLifecycleClient();
const snapshot = client.state();
void snapshot.state;
// #endregion state
