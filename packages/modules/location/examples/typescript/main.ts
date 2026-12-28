import { Accuracy, AuthorizationStatus, LocationClient } from '../../web/ts/location_hybrid.generated.js';

// #region watch
const client = new LocationClient();
if (client.authorizationStatus() === AuthorizationStatus.Granted) {
  const watchId = client.startWatch({
    distanceFilterM: 25.0,
    minIntervalMs: 1000,
    timeoutMs: 10000,
    accuracy: Accuracy.Balanced,
    reserved0: 0,
    reserved1: 0,
    reserved2: 0,
    reserved3: 0,
  });
  client.stopWatch(watchId);
}
// #endregion watch
