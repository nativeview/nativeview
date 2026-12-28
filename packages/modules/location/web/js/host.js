// @ts-check
/** @typedef {import('../ts/location_hybrid.generated.js').AuthorizationStatus} AuthorizationStatus */
/** @typedef {import('../ts/location_hybrid.generated.js').LocationFix} LocationFix */
/** @typedef {import('../ts/location_hybrid.generated.js').WatchConfig} WatchConfig */
/** @typedef {import('../ts/location_hybrid.generated.js').GeofenceRegion} GeofenceRegion */

/** @type {Map<string, (container: HTMLElement, props: Uint8Array) => { update?: (props: Uint8Array) => void, dispose?: () => void }>} */
const mapAdapters = new Map();

/** Register a MapLibre GL JS, Google Maps, or custom map adapter for `NvMapView`.
 * @param {string} name
 * @param {(container: HTMLElement, props: Uint8Array) => { update?: (props: Uint8Array) => void, dispose?: () => void }} factory */
export function registerMapAdapter(name, factory) {
  mapAdapters.set(name, factory);
}

/** Resolve a registered map adapter by preferred provider name, falling back to any registered adapter.
 * @param {string} [preferred] */
export function resolveMapAdapter(preferred) {
  if (preferred && mapAdapters.has(preferred)) return mapAdapters.get(preferred);
  for (const key of ['maplibre', 'google_maps', 'fallback']) {
    if (mapAdapters.has(key)) return mapAdapters.get(key);
  }
  return mapAdapters.values().next().value;
}

/** @param {number} lat1 @param {number} lon1 @param {number} lat2 @param {number} lon2 */
function haversineM(lat1, lon1, lat2, lon2) {
  const rad = Math.PI / 180;
  const dLat = (lat2 - lat1) * rad * 0.5;
  const dLon = (lon2 - lon1) * rad * 0.5;
  const a = Math.sin(dLat) ** 2 + Math.cos(lat1 * rad) * Math.cos(lat2 * rad) * Math.sin(dLon) ** 2;
  return 2 * 6371008.8 * Math.asin(Math.sqrt(Math.min(1, Math.max(0, a))));
}

/** @param {GeolocationPosition} pos @returns {LocationFix} */
function toFix(pos) {
  const c = pos.coords;
  return {
    latitude: c.latitude,
    longitude: c.longitude,
    altitudeM: typeof c.altitude === 'number' ? c.altitude : Number.NaN,
    horizontalAccuracyM: typeof c.accuracy === 'number' ? c.accuracy : -1,
    verticalAccuracyM: typeof c.altitudeAccuracy === 'number' ? c.altitudeAccuracy : -1,
    speedMps: typeof c.speed === 'number' ? c.speed : -1,
    headingDeg: typeof c.heading === 'number' ? c.heading : -1,
    timestampMs: BigInt(Math.trunc(pos.timestamp ?? Date.now())),
  };
}

/** @type {import('../ts/location_hybrid.generated.js').CreateLocationHost} */
export const createLocationHost = (events, rt) => {
  const nav = globalThis.navigator;
  const geo = nav?.geolocation;
  /** @type {AuthorizationStatus} */
  let status = geo ? 0 : 6;
  let disposed = false;
  let nextWatchId = 1;
  /** @type {number | null} */
  let fenceWatchId = null;
  /** @type {PermissionStatus | undefined} */
  let permStatus;
  /** @type {Map<number, { browserId: number, config: WatchConfig, last?: LocationFix }>} */
  const watches = new Map();
  /** @type {Map<string, { region: GeofenceRegion, inside?: boolean }>} */
  const fences = new Map();
  /** @type {Map<number, () => void>} */
  const cancels = new Map();

  /** @param {AuthorizationStatus} next */
  function setStatus(next) {
    if (disposed || status === next) return;
    status = next;
    events.authorizationChanged(next);
  }

  /** @param {PermissionState} state @returns {AuthorizationStatus} */
  const mapPerm = state => state === 'granted' ? 1 : state === 'denied' ? 3 : 0;

  if (geo && nav?.permissions?.query) {
    nav.permissions.query({ name: 'geolocation' }).then(p => {
      if (disposed) return;
      permStatus = p;
      setStatus(mapPerm(p.state));
      p.onchange = () => setStatus(mapPerm(p.state));
    }).catch(() => {});
  }

  /** @param {LocationFix} fix */
  function evaluateFences(fix) {
    for (const [id, entry] of fences) {
      const inside = haversineM(fix.latitude, fix.longitude, entry.region.latitude, entry.region.longitude) <= entry.region.radiusM;
      if (inside && entry.inside !== true && entry.region.notifyOnEntry) events.geofenceEvent(id, 0, fix);
      else if (!inside && entry.inside === true && entry.region.notifyOnExit) events.geofenceEvent(id, 1, fix);
      entry.inside = inside;
    }
  }

  /** Keep a background geolocation watch active whenever geofences exist with no regular watch. */
  function syncFenceWatch() {
    const need = !disposed && !!geo && fences.size > 0 && watches.size === 0;
    if (need && fenceWatchId === null && geo) {
      fenceWatchId = geo.watchPosition(
        pos => { if (!disposed && fences.size > 0) { setStatus(1); evaluateFences(toFix(pos)); } },
        err => { if (err?.code === 1) setStatus(2); },
        { enableHighAccuracy: false, maximumAge: 5000, timeout: Infinity },
      );
    } else if (!need && fenceWatchId !== null) {
      geo?.clearWatch(fenceWatchId);
      fenceWatchId = null;
    }
  }

  /** @param {GeolocationPositionError} err */
  const mapGeoError = err => {
    if (err?.code === 1) { setStatus(2); return rt.fail(rt.PermissionDenied, err.message || 'Location denied'); }
    if (err?.code === 3) return rt.fail(rt.Cancelled, err.message || 'Location timeout');
    return rt.fail(rt.IoError, err?.message || 'Position unavailable');
  };

  return {
    authorizationStatus: () => status,
    async requestAuthorization(_always, id) {
      if (!geo) return 6;
      return new Promise((resolve, reject) => {
        let done = false;
        cancels.set(id, () => { done = true; cancels.delete(id); reject(rt.fail(rt.Cancelled, 'Cancelled')); });
        geo.getCurrentPosition(
          () => { if (done) return; done = true; cancels.delete(id); setStatus(1); resolve(1); },
          err => { if (done) return; done = true; cancels.delete(id); if (err?.code === 1) { setStatus(2); resolve(2); } else resolve(status); },
          { enableHighAccuracy: false, maximumAge: 60000, timeout: 10000 },
        );
      });
    },
    currentPosition(accuracy, timeoutMs, id) {
      if (!geo) return Promise.reject(rt.fail(rt.Unsupported, 'Geolocation unavailable'));
      return new Promise((resolve, reject) => {
        let done = false;
        cancels.set(id, () => { done = true; cancels.delete(id); reject(rt.fail(rt.Cancelled, 'Cancelled')); });
        geo.getCurrentPosition(
          pos => { if (done) return; done = true; cancels.delete(id); setStatus(1); const fix = toFix(pos); evaluateFences(fix); resolve(fix); },
          err => { if (done) return; done = true; cancels.delete(id); reject(mapGeoError(err)); },
          { enableHighAccuracy: accuracy >= 2, timeout: timeoutMs > 0 ? timeoutMs : Infinity, maximumAge: accuracy === 0 ? 60000 : 0 },
        );
      });
    },
    startWatch(config) {
      if (!Number.isFinite(config.distanceFilterM) || config.distanceFilterM < 0) throw rt.fail(rt.InvalidArg, 'Invalid distanceFilterM');
      if (!geo) throw rt.fail(rt.Unsupported, 'Geolocation unavailable');
      const watchId = nextWatchId++;
      /** @type {{ browserId: number, config: WatchConfig, last?: LocationFix }} */
      const entry = { browserId: 0, config };
      entry.browserId = geo.watchPosition(
        pos => {
          if (disposed || !watches.has(watchId)) return;
          setStatus(1);
          const fix = toFix(pos);
          evaluateFences(fix);
          if (config.distanceFilterM <= 0 || !entry.last ||
              haversineM(entry.last.latitude, entry.last.longitude, fix.latitude, fix.longitude) >= config.distanceFilterM) {
            entry.last = fix;
            events.position(watchId, fix);
          }
        },
        err => { if (err?.code === 1) setStatus(2); },
        { enableHighAccuracy: config.accuracy >= 2, timeout: config.timeoutMs > 0 ? config.timeoutMs : Infinity, maximumAge: 0 },
      );
      watches.set(watchId, entry);
      syncFenceWatch();
      return watchId;
    },
    stopWatch(watchId) {
      if (watchId === 0) throw rt.fail(rt.InvalidArg, 'watchId == 0');
      const entry = watches.get(watchId);
      if (!entry) throw rt.fail(rt.NotFound, 'Unknown watch');
      watches.delete(watchId);
      geo?.clearWatch(entry.browserId);
      syncFenceWatch();
    },
    addGeofence(region) {
      if (!region.id?.trim() || !Number.isFinite(region.latitude) || !Number.isFinite(region.longitude) ||
          region.latitude < -90 || region.latitude > 90 || region.longitude < -180 || region.longitude > 180 ||
          !Number.isFinite(region.radiusM) || region.radiusM < 1 || (!region.notifyOnEntry && !region.notifyOnExit)) {
        throw rt.fail(rt.InvalidArg, 'Invalid geofence');
      }
      if (!geo) throw rt.fail(rt.Unsupported, 'Geolocation unavailable');
      fences.set(region.id, { region });
      syncFenceWatch();
    },
    removeGeofence(id) {
      if (!id?.trim()) throw rt.fail(rt.InvalidArg, 'Empty geofence id');
      if (!fences.delete(id)) throw rt.fail(rt.NotFound, 'Unknown geofence');
      syncFenceWatch();
    },
    reverseGeocode(lat, lon) {
      if (!Number.isFinite(lat) || !Number.isFinite(lon) || lat < -90 || lat > 90 || lon < -180 || lon > 180) {
        return Promise.reject(rt.fail(rt.InvalidArg, 'Invalid coordinates'));
      }
      return Promise.reject(rt.fail(rt.Unsupported, 'Browser has no built-in reverse geocoder'));
    },
    cancel: id => cancels.get(id)?.(),
    dispose() {
      disposed = true;
      if (permStatus) permStatus.onchange = null;
      for (const cancel of cancels.values()) cancel();
      cancels.clear();
      for (const entry of watches.values()) geo?.clearWatch(entry.browserId);
      watches.clear();
      fences.clear();
      syncFenceWatch();
    },
  };
};
