import { SensorAvailability, SensorKind, SensorsClient } from '../../web/ts/sensors_hybrid.generated.js';

// #region stream
const client = new SensorsClient();
if (client.availability(SensorKind.Attitude) === SensorAvailability.Available) {
  const subId = client.subscribe(SensorKind.Attitude, 20);
  client.unsubscribe(subId);
}
// #endregion stream
