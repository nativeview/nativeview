import test from 'node:test';
import assert from 'node:assert/strict';
import { createLocationHost, registerMapAdapter, resolveMapAdapter } from './host.js';

const rt = {
  Unsupported: -1,
  InvalidArg: -4,
  NotFound: -5,
  Cancelled: -6,
  PermissionDenied: -7,
  IoError: -8,
  fail: (code, msg) => Object.assign(new Error(`${code}:${msg}`), { code }),
};

test('one-shot position, watch distance filter, geofences, and cleanup', async () => {
  const activeWatches = new Map();
  let nextBrowserId = 10;
  Object.defineProperty(globalThis, 'navigator', {
    configurable: true,
    value: {
      geolocation: {
        getCurrentPosition(ok) {
          ok({ coords: { latitude: 37.7749, longitude: -122.4194, accuracy: 5, altitude: 10, altitudeAccuracy: 2, speed: 0, heading: 90 }, timestamp: 1000 });
        },
        watchPosition(ok) {
          const id = nextBrowserId++;
          activeWatches.set(id, ok);
          return id;
        },
        clearWatch(id) { activeWatches.delete(id); },
      },
    },
  });
  const fixes = [];
  const auth = [];
  const fences = [];
  const host = createLocationHost({
    position: (id, fix) => fixes.push([id, fix]),
    authorizationChanged: s => auth.push(s),
    geofenceEvent: (id, tr, fix) => fences.push([id, tr, fix.latitude]),
  }, rt);

  const fix = await host.currentPosition(2, 5000, 1);
  assert.equal(fix.latitude, 37.7749);
  assert.equal(host.authorizationStatus(), 1);
  assert.deepEqual(auth, [1]);

  // Adding a geofence with zero active watches activates a background watch automatically.
  host.addGeofence({ id: 'hq', latitude: 37.7749, longitude: -122.4194, radiusM: 100, notifyOnEntry: true, notifyOnExit: true });
  assert.equal(activeWatches.size, 1);
  const watchId = host.startWatch({ distanceFilterM: 50, minIntervalMs: 0, timeoutMs: 0, accuracy: 2 });
  // Regular watch supersedes the background geofence watch so only one watch runs.
  assert.equal(activeWatches.size, 1);
  const emit = pos => { for (const cb of activeWatches.values()) cb(pos); };

  emit({ coords: { latitude: 37.7749, longitude: -122.4194, accuracy: 5 }, timestamp: 2000 });
  emit({ coords: { latitude: 37.77494, longitude: -122.4194, accuracy: 5 }, timestamp: 3000 });
  emit({ coords: { latitude: 37.785, longitude: -122.4194, accuracy: 5 }, timestamp: 4000 });

  assert.equal(fixes.length, 2);
  assert.equal(fixes[0][0], watchId);
  assert.deepEqual(fences.map(([id, tr]) => [id, tr]), [['hq', 0], ['hq', 1]]);

  // Stopping the user watch keeps a background watch alive while the geofence remains registered.
  host.stopWatch(watchId);
  assert.equal(activeWatches.size, 1);
  emit({ coords: { latitude: 37.7749, longitude: -122.4194, accuracy: 5 }, timestamp: 5000 });
  assert.deepEqual(fences.map(([id, tr]) => [id, tr]), [['hq', 0], ['hq', 1], ['hq', 0]]);

  // Removing the last geofence clears the background watch completely.
  host.removeGeofence('hq');
  assert.equal(activeWatches.size, 0);
  host.dispose();
});

test('honest Unsupported when navigator.geolocation is absent and map adapter seam', async () => {
  Object.defineProperty(globalThis, 'navigator', { configurable: true, value: {} });
  const host = createLocationHost({ position() {}, authorizationChanged() {}, geofenceEvent() {} }, rt);
  assert.equal(host.authorizationStatus(), 6);
  assert.equal(await host.requestAuthorization(false, 1), 6);
  await assert.rejects(host.currentPosition(1, 0, 2), /-1:/);
  assert.throws(() => host.startWatch({ distanceFilterM: 0, minIntervalMs: 0, timeoutMs: 0, accuracy: 1 }), /-1:/);
  assert.throws(() => host.addGeofence({ id: 'hq', latitude: 0, longitude: 0, radiusM: 50, notifyOnEntry: true, notifyOnExit: false }), /-1:/);

  const factory = () => ({ update() {}, dispose() {} });
  registerMapAdapter('maplibre', factory);
  assert.equal(resolveMapAdapter('maplibre'), factory);
  assert.equal(resolveMapAdapter('auto'), factory);
});
